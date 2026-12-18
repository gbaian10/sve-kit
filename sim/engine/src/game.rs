//! Authoritative state, deterministic transitions and player packets.

#![expect(
    clippy::indexing_slicing,
    reason = "Validated JSON uses total read indexing; writes target constructed objects."
)]

use crate::game::object_state::{Flag, ObjectNumber, ObjectText};
use crate::ir::{AdditionalMaterial, RuntimeReceiptId};

pub mod assist;
mod combat;
mod damage;
mod effects;
mod extensions;
pub mod internal;
mod keywords;
mod knowledge;
mod legal;
mod limit_break;
mod memo;
mod movement;
mod object_state;
mod object_table;
mod opening;
mod placement;
pub mod player;
mod player_state;
mod progression;
mod randomness;
#[cfg(feature = "runner")]
mod referee;
#[cfg(all(test, feature = "runner"))]
#[path = "../tests/support/repository.rs"]
mod repository;
#[cfg(all(test, feature = "runner"))]
use crate::battle::tests::rule_fixtures;
pub mod replay;
mod resources;
mod restrictions;
mod rule_event;
mod rules;
#[cfg(all(test, feature = "runner"))]
#[path = "../tests/selfplay/run.rs"]
mod selfplay;
mod state_rules;
mod statistics;
mod temporal;
mod tokens;
mod tracked;
mod turn_state;
mod turns;
mod view;

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::sync::Arc;
use core::{fmt, result};
use internal::memo::{memoized, memoized_source_availability};
use knowledge::ViewerKnowledge;
use object_state::ObjectState;
use object_table::{Locate, ObjectNumbers, ObjectSlot, ObjectSnapshot, ObjectTable};
use player_state::{Leader, Member, Players, Pp, Seat, Zone, Zones};
use randomness::{RandomCursors, RandomScripts};
use rule_event::EventCause;
use tracked::{Numbering, Tracked, Unfactored};
use turn_state::{Flow, GameOutcome, Room, Turn};

use serde::ser::Error as _;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Value, json};

use crate::catalog::{Catalog, PrintedFaceFacts, PrintingSlot, RuntimeCards};
use crate::random::Random;
use crate::{EngineFailure, Result, invalid};

/// Seat or referee requesting an observation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// Full server state, never sent to a player.
    Referee,
    /// First seat's old player packet; test and runner driver only.
    #[cfg(feature = "runner")]
    P1,
    /// Second seat's old player packet; test and runner driver only.
    #[cfg(feature = "runner")]
    P2,
}

impl View {
    pub(crate) const fn player(self) -> Option<&'static str> {
        match self {
            Self::Referee => None,
            #[cfg(feature = "runner")]
            Self::P1 => Some("P1"),
            #[cfg(feature = "runner")]
            Self::P2 => Some("P2"),
        }
    }
}

/// Outcome and causal events emitted by an authoritative transition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    /// Resolution, rejection, pause, cancellation or game end.
    pub outcome: String,
    /// Immutable events with causal references and simultaneous group identities.
    pub events: Vec<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PrintedFace {
    card: String,
    face: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CopiedCharacteristics {
    print: PrintedFace,
    cost: PrintedFace,
    replaced_form: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Object {
    id: String,
    card: String,
    #[serde(skip)]
    printing_slot: Option<PrintingSlot>,
    owner: String,
    controller: String,
    zone: String,
    generation: u64,
    state: ObjectState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    copied_characteristics: Option<CopiedCharacteristics>,
}

pub(in crate::game) const RESOURCE_LINKS: [(&str, &str); 2] = [("出走", "race"), ("憑依", "drive")];

impl Object {
    fn uses_unmodified_front_face(&self) -> bool {
        self.copied_characteristics.is_none()
            && self.state.evolved_with().is_none()
            && self.state.is_front()
    }

    /// `require_object_abilities` accepts such an object without reading anything else.
    fn has_admitted_front_face(&self, definitions: &RuntimeCards) -> bool {
        self.uses_unmodified_front_face()
            && self
                .printing_slot
                .is_some_and(|slot| definitions.is_loaded(slot))
    }

    /// When the table key matches, loaded fixture validation only needs these state fields.
    fn carries_fixture_state(&self) -> bool {
        !self.state.fixture_keywords().is_empty()
            || RESOURCE_LINKS
                .iter()
                .any(|(kind, _)| self.state.resource_members(kind).next().is_some())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Player {
    leader: Leader,
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    unlimited_hand: bool,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    double_fanfare: BTreeSet<i64>,
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    defense_protected: bool,
    pp: Pp,
    ep: i64,
    ep_capacity: i64,
    sep: i64,
    sep_available_from: Option<u64>,
    construction: String,
    title: String,
    title_code: String,
    deck_list: Arc<Value>,
    zones: Zones,
}

impl Player {
    const fn set_ep(&mut self, amount: i64) {
        self.ep = amount;
        // Recoveries reuse spent slots; increases beyond the existing pool add slots.
        if amount > self.ep_capacity {
            self.ep_capacity = amount;
        }
    }
}

fn sep_unlock_turn(first_player: &str, seat: &str) -> u64 {
    // CR 12.2.4 fixes the own-turn threshold shared by allocation and native payment checks.
    if first_player == seat { 7 } else { 6 }
}

#[derive(Debug, Clone, Default)]
struct Frame {
    source: String,
    source_generation: Option<u64>,
    entry_source: Option<internal::EntrySource>,
    entry_payment: Option<(RuntimeReceiptId, Vec<AdditionalMaterial>)>,
    controller: String,
    values: BTreeMap<String, Value>,
    reference: Value,
    decision: Value,
    cause: EventCause,
    movement_rules: BTreeMap<String, &'static str>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct EventOccurrence {
    event: String,
    subject: String,
    count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::rc_buffer,
    reason = "Forks share turn histories until one branch appends a fact."
)]
struct State {
    players: Players,
    objects: ObjectTable,
    #[serde(serialize_with = "turn_state::serialize_sorted")]
    turn: Turn,
    #[serde(serialize_with = "turn_state::serialize_sorted")]
    room: Option<Arc<Room>>,
    #[serde(serialize_with = "turn_state::serialize_sorted")]
    flow: Flow,
    // Declaration and rollback branches share these facts until the branch changes them.
    // Shared keys: a fork that writes one counter copies the map without copying its keys.
    counters: Arc<BTreeMap<Arc<str>, i64>>,
    #[serde(default)]
    event_occurrences: BTreeMap<String, EventOccurrence>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    ir_subject_history: Arc<Vec<internal::SubjectHistoryFact>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    ir_discard_traits: Arc<BTreeMap<String, Vec<BTreeSet<String>>>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    ir_field_entries: Arc<BTreeMap<String, internal::FieldEntry>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    ir_damage_history: Arc<Vec<internal::DamageHistoryFact>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    ir_stat_gain_history: Vec<internal::StatGainHistoryFact>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    ir_ub_history: Vec<internal::AbilityPlayHistoryFact>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    ir_quick_activation_history: Vec<internal::AbilityPlayHistoryFact>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    ir_dice_history: Vec<internal::DiceHistoryFact>,
    knowledge: ViewerKnowledge,
    #[serde(rename = "facts")]
    fixture_facts: Value,
    #[serde(
        serialize_with = "turn_state::serialize_outcome",
        deserialize_with = "turn_state::deserialize_outcome"
    )]
    game: Option<GameOutcome>,
    #[serde(serialize_with = "turn_state::serialize_sorted")]
    random: Option<Arc<RandomScripts>>,
    random_index: usize,
    #[serde(default)]
    random_cursors: RandomCursors,
    schedule: turns::TurnSchedule,
    rng: Random,
    next_object: u64,
    next_event: u64,
    next_group: u64,
    next_decision: u64,
    draws_failed: BTreeSet<String>,
    /// Names snapshots, executions and question tokens.
    #[serde(default)]
    ir_epoch: Unfactored<u64>,
    /// Typed physical identities; numbers are never reassigned within one game.
    #[serde(default)]
    ir_objects: ObjectNumbers,
    #[serde(default)]
    next_ir_object: u64,
    #[serde(default)]
    ir_numeric: Arc<BTreeMap<String, internal::NumericState>>,
    #[serde(default)]
    ir_keywords: Arc<BTreeMap<String, internal::KeywordState>>,
    #[serde(default)]
    ir_ability_suppression: BTreeMap<String, internal::SuppressionState>,
    #[serde(default)]
    ir_cost: BTreeMap<String, internal::CostState>,
    #[serde(default)]
    ir_no_stand: Vec<internal::StandLock>,
    #[serde(default)]
    ir_attack_restrictions: Vec<internal::AttackLock>,
    #[serde(default)]
    ir_ability_restrictions: Vec<internal::AbilityLock>,
    #[serde(default)]
    ir_drive_gained: BTreeMap<String, u64>,
    #[serde(default)]
    ir_no_leader_attack: BTreeMap<String, internal::LeaderAttackLock>,
    #[serde(default)]
    ir_preventions: Vec<internal::PreventionState>,
    #[serde(default)]
    next_ir_effect: u64,
    /// Orders proper plays.
    #[serde(default)]
    ir_play_clock: Unfactored<u64>,
}

/// A cloneable game. Only this type resolves effects, creates prompts and hides private state.
#[derive(Clone, Serialize, Deserialize)]
pub struct Game {
    catalog: Arc<Catalog>,
    #[serde(deserialize_with = "knowledge::deserialize_state")]
    state: Tracked<State>,
    #[serde(skip)]
    emitted: Vec<Value>,
    #[serde(skip)]
    skip_step_events: bool,
    #[serde(skip)]
    node: Arc<str>,
    // Checkpoints and forks can retain the same suspended execution until an answer resumes it.
    #[serde(
        default,
        skip_deserializing,
        skip_serializing_if = "Option::is_none",
        serialize_with = "internal::serialize_idle"
    )]
    typed: Option<Arc<internal::Execution>>,
    #[serde(
        default,
        skip_deserializing,
        skip_serializing_if = "BTreeMap::is_empty",
        serialize_with = "internal::serialize_prepared"
    )]
    prepared: BTreeMap<u64, internal::PreparedPlay>,
    #[serde(
        default,
        skip_deserializing,
        skip_serializing_if = "runtime_is_empty",
        serialize_with = "serialize_runtime"
    )]
    card_runtime: Tracked<internal::CardRuntime>,
    #[serde(skip)]
    player_fault: Option<EngineFailure>,
    #[serde(skip)]
    replay: replay::Coordinates,
    #[serde(skip)]
    player_epoch: u64,
    #[serde(skip)]
    player_inputs: player::InputCache,
    #[serde(skip)]
    stop_inputs: player::StopInputs,
    #[serde(skip)]
    player_evolution: Option<Box<internal::EvolutionDeclaration>>,
    #[serde(skip)]
    player_events: player::events::Journal,
    #[serde(skip)]
    player_notices: player::notices::Notices,
    #[cfg(feature = "runner")]
    #[serde(skip)]
    referee_events: Option<Vec<Value>>,
}

#[expect(
    clippy::missing_fields_in_debug,
    reason = "Viewer event history is transport state, outside the authority snapshot."
)]
impl fmt::Debug for Game {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut debug = f.debug_struct("Game");
        // Selected catalogs are immutable and shared; ordinary games also support save round trips.
        if self.card_runtime.uses_selection() {
            debug.field("catalog", &Arc::as_ptr(&self.catalog));
        } else {
            debug.field("catalog", &self.catalog);
        }
        debug
            .field("state", &self.state)
            .field("emitted", &self.emitted)
            .field("node", &self.node)
            .field("typed", &self.typed)
            .field("prepared", &self.prepared)
            .field("card_runtime", &self.card_runtime)
            .field("player_fault", &self.player_fault)
            .field("player_epoch", &self.player_epoch)
            .field("player_evolution", &self.player_evolution)
            .finish()
    }
}

const POSITION_ZONES: [Zone; 15] = [
    Zone::Deck,
    Zone::EvolveDeck,
    Zone::Hand,
    Zone::Field,
    Zone::Ex,
    Zone::Cemetery,
    Zone::Banish,
    Zone::Resolution,
    Zone::Evolution,
    Zone::Race,
    Zone::Drive,
    Zone::Trigger,
    Zone::Equipment,
    Zone::LimitBreak,
    Zone::Void,
];

fn runtime_is_empty(runtime: &Tracked<internal::CardRuntime>) -> bool {
    runtime.is_empty()
}

fn serialize_runtime<S>(_: &Tracked<internal::CardRuntime>, _: S) -> result::Result<S::Ok, S::Error>
where
    S: Serializer,
{
    Err(S::Error::custom(
        "loaded internal cards have no save format",
    ))
}

pub(crate) fn string(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}
pub(crate) fn int(value: &Value) -> i64 {
    value.as_i64().unwrap_or_default()
}
pub(crate) fn list(value: &Value) -> Vec<Value> {
    value.as_array().cloned().unwrap_or_default()
}
pub(crate) fn other(player: &str) -> &'static str {
    if player == "P1" { "P2" } else { "P1" }
}
pub(crate) fn scalar(value: &Value) -> i64 {
    value
        .as_i64()
        .or_else(|| {
            let v = value.as_str()?;
            v.parse().ok()
        })
        .unwrap_or_default()
}

impl Game {
    /// Builds a neutral position without reading question identifiers or expected answers.
    /// The host keeps the seed private: it protects shuffles and viewer handle streams.
    ///
    /// # Errors
    /// Rejects missing card facts, malformed positions and unsupported historical state.
    pub fn new(
        catalog: Arc<Catalog>,
        setup: &Value,
        facts: &Value,
        random: &Value,
        seed: &str,
    ) -> Result<Self> {
        let mut game = Self::unopened(catalog, setup, random, seed)?;
        game.state.fixture_facts = facts.clone();
        if setup["pregame"] == true {
            game.initialize_opening()?;
        }
        Ok(game)
    }

    /// Builds the position without the pregame procedures, which read card abilities.
    #[expect(
        clippy::too_many_lines,
        reason = "All initial authoritative fields are assembled together for snapshot auditing."
    )]
    pub(super) fn unopened(
        catalog: Arc<Catalog>,
        setup: &Value,
        random: &Value,
        seed: &str,
    ) -> Result<Self> {
        let mut position = Self::prepare_opening(setup);
        if position["history"] == "none" {
            position["semantic_state"] = json!({});
        }
        if !list(&position["turn"]["extra_turns"]).is_empty() {
            return Err(EngineFailure::Unsupported(
                "legacy extra-turn state does not record the suspended normal turn".into(),
            ));
        }
        let turn: Turn = serde_json::from_value(position["turn"].clone()).map_err(invalid)?;
        let room = serde_json::from_value(position["room"].clone()).map_err(invalid)?;
        let random = serde_json::from_value(random.clone()).map_err(invalid)?;
        let mut objects = ObjectTable::default();
        let mut read_player = |seat: Seat| {
            let seat = seat.name();
            let entry = &position["players"][seat];
            let title_code = catalog
                .rule_bindings
                .title_code(string(&entry["title_code"]), string(&entry["title"]))?;
            if entry["construction"] == "title" && title_code.is_none() {
                return Err(EngineFailure::Unsupported(
                    "title construction requires a registered title".into(),
                ));
            }
            let mut zones = Zones::default();
            for kind in POSITION_ZONES {
                let zone = kind.name();
                let mut ids = Vec::new();
                for item in entry["zones"][zone].as_array().into_iter().flatten() {
                    if item.get("filler").is_some() {
                        ids.push(serde_json::from_value(item.clone()).map_err(invalid)?);
                        continue;
                    }
                    let id = string(&item["id"]).to_owned();
                    if id.starts_with("vobj:") {
                        return Err(invalid("reserved physical object identity"));
                    }
                    let card = string(&item["card"]).to_owned();
                    let owner = item["owner"].as_str().unwrap_or(seat);
                    if !matches!(owner, "P1" | "P2") {
                        return Err(invalid("object owner must be a player"));
                    }
                    let face_index = if item["state"]["evolved_with"].is_string() {
                        0
                    } else {
                        usize::try_from(int(&item["state"]["face"])).map_err(invalid)?
                    };
                    let face = catalog.face(&card, face_index)?;
                    if face["card_type"] == limit_break::TREASURE
                        && !matches!(zone, "ex" | "limit_break" | "void")
                    {
                        return Err(invalid("treasure outside EX or limit-break area"));
                    }
                    let mut attrs = json!({"power":scalar(&face["power"]),"hp":scalar(&face["hp"]),"max_hp":scalar(&face["hp"]),"acted":false,"evolved":false,"entered_this_turn":false,"face":face_index,"damage":0_i64,"counters":{},"keywords":[],"silenced":false,"stats_increased_this_turn":false});
                    if let Some(patch) = item.get("state") {
                        let patch = patch
                            .as_object()
                            .ok_or_else(|| invalid("invalid object state"))?;
                        for (key, value) in patch {
                            attrs[key] = value.clone();
                        }
                    }
                    catalog.import_attributes(&mut attrs)?;
                    if item["state"].get("damage").is_some() && item["state"].get("hp").is_none() {
                        attrs["hp"] =
                            json!(int(&attrs["hp"]).saturating_sub(int(&attrs["damage"])));
                    }
                    if zone == "banish" && attrs.get("face_up").is_none() {
                        attrs["face_up"] = json!(true);
                    }
                    if zone == "evolve_deck" {
                        attrs["face_up"] = json!(false);
                    }
                    if let Some(face_up) = item.get("face_up") {
                        attrs["face_up"] = face_up.clone();
                    }
                    if !objects.insert(Object {
                        id: id.clone(),
                        printing_slot: catalog.printing_slot(&card),
                        card,
                        owner: owner.into(),
                        controller: seat.into(),
                        zone: zone.into(),
                        generation: 0,
                        state: serde_json::from_value(attrs).map_err(invalid)?,
                        copied_characteristics: None,
                    }) {
                        return Err(invalid(format!("duplicate physical id: {id}")));
                    }
                    ids.push(Member::placed(&objects, &id));
                }
                zones.insert(kind, ids);
            }
            let ep = int(&entry["ep"]);
            let ep_capacity = match entry.get("ep_capacity") {
                Some(value) => value
                    .as_i64()
                    .ok_or_else(|| invalid("invalid EP capacity"))?,
                None => ep,
            };
            if !(0..=ep_capacity).contains(&ep) {
                return Err(invalid("EP must fit its nonnegative capacity"));
            }
            let sep = int(&entry["sep"]);
            if sep < 0 {
                return Err(invalid("SEP cannot be negative"));
            }
            let sep_available_from = match entry.get("sep_available_from") {
                Some(Value::Null) => None,
                Some(value) => Some(value.as_u64().ok_or_else(|| invalid("invalid SEP turn"))?),
                None => (sep > 0)
                    .then(|| sep_unlock_turn(turn.first_player().map_or("", Seat::name), seat)),
            };
            if sep > 0 && sep_available_from.is_none() {
                return Err(invalid("allocated SEP requires an unlock turn"));
            }
            Ok(Player {
                leader: Leader::from_legacy(entry["leader"].clone()),
                unlimited_hand: false,
                double_fanfare: BTreeSet::new(),
                defense_protected: false,
                pp: serde_json::from_value(entry["pp"].clone()).map_err(invalid)?,
                ep,
                ep_capacity,
                sep,
                sep_available_from,
                construction: string(&entry["construction"]).into(),
                title: string(&entry["title"]).into(),
                title_code: title_code.unwrap_or_default(),
                deck_list: Arc::new(entry["deck_list"].clone()),
                zones,
            })
        };
        let players = Players::new([read_player(Seat::P1)?, read_player(Seat::P2)?]);
        let mut state = State {
            players,
            objects,
            turn,
            room,
            flow: Flow::MAIN,
            counters: Arc::default(),
            event_occurrences: BTreeMap::new(),
            ir_subject_history: Arc::default(),
            ir_discard_traits: Arc::default(),
            ir_field_entries: Arc::default(),
            ir_damage_history: Arc::default(),
            ir_stat_gain_history: Vec::new(),
            ir_ub_history: Vec::new(),
            ir_quick_activation_history: Vec::new(),
            ir_dice_history: Vec::new(),
            knowledge: ViewerKnowledge::default(),
            fixture_facts: Value::Null,
            game: None,
            random,
            random_index: 0,
            random_cursors: RandomCursors::default(),
            schedule: turns::TurnSchedule::load(&position["semantic_state"]["turn_schedule"])?,
            rng: Random::new(seed),
            next_object: 1,
            next_event: 1,
            next_group: 1,
            next_decision: 1,
            draws_failed: BTreeSet::new(),
            ir_epoch: Unfactored::new(0),
            ir_objects: ObjectNumbers::default(),
            next_ir_object: 0,
            ir_numeric: Arc::default(),
            ir_keywords: Arc::default(),
            ir_ability_suppression: BTreeMap::new(),
            ir_cost: BTreeMap::new(),
            ir_no_stand: Vec::new(),
            ir_attack_restrictions: Vec::new(),
            ir_ability_restrictions: Vec::new(),
            ir_drive_gained: BTreeMap::new(),
            ir_no_leader_attack: BTreeMap::new(),
            ir_preventions: Vec::new(),
            next_ir_effect: 0,
            ir_play_clock: Unfactored::new(0),
        };
        for seat in Seat::ALL {
            state.knowledge.ensure(seat);
            let seat = seat.name();
            for counter in [
                "cards_played",
                "evolve_played",
                "evolutions",
                "leader_damaged",
                "leader_hp_decreased",
                "leader_hp_increased",
                "leader_hp_increase_count",
                "ub_activated",
                "discarded",
                "attacks",
                "earth_rite_stack_removed",
            ] {
                Arc::make_mut(&mut state.counters).insert(format!("{seat}.{counter}").into(), 0);
            }
        }
        if let Some(counters) = position["semantic_state"]["counters_this_turn"].as_object() {
            for (key, value) in counters {
                if let Some(entries) = value.as_object() {
                    for (name, count) in entries {
                        if let Some(count) = count.as_i64() {
                            Arc::make_mut(&mut state.counters)
                                .insert(format!("{key}.{name}").into(), count);
                        }
                    }
                } else if let Some(count) = value.as_i64() {
                    Arc::make_mut(&mut state.counters).insert(key.as_str().into(), count);
                } else {
                    return Err(invalid("turn counter must be an integer or player map"));
                }
            }
        }
        let mut game = Self {
            catalog,
            state: Tracked::new(state),
            emitted: Vec::new(),
            skip_step_events: false,
            node: "opening".into(),
            typed: None,
            prepared: BTreeMap::new(),
            card_runtime: Tracked::default(),
            player_fault: None,
            replay: replay::Coordinates::default(),
            player_epoch: 0,
            player_inputs: player::InputCache::default(),
            stop_inputs: player::StopInputs::default(),
            player_evolution: None,
            player_events: player::events::Journal::default(),
            player_notices: player::notices::Notices::default(),
            #[cfg(feature = "runner")]
            referee_events: None,
        };
        game.initialize_evolved(&position)?;
        game.initialize_limit_breaks()?;
        game.initialize_history(&position)?;
        for seat in ["P1", "P2"] {
            let visible = game
                .state
                .objects
                .values()
                .filter(|object| {
                    object.zone != "void"
                        && !(object.zone == "banish"
                            && object.state.flag(Flag::FaceUp) == Some(false))
                        && (!matches!(object.zone.as_str(), "hand" | "deck" | "evolve_deck")
                            || (object.controller == seat && object.zone != "deck")
                            || (object.zone == "evolve_deck" && object.state.is(Flag::FaceUp)))
                })
                .map(|object| object.id.clone())
                .collect::<Vec<_>>();
            game.learn_members(seat, &visible, true)?;
        }
        Ok(game)
    }

    fn initialize_evolved(&mut self, setup: &Value) -> Result<()> {
        let ids: Vec<_> = self.state.objects.keys().map(str::to_owned).collect();
        for id in ids {
            let object = self.object(&id)?.clone();
            let evolved = object.state.evolved_with().unwrap_or_default();
            if evolved.is_empty() {
                continue;
            }
            let face = self.face(evolved)?.clone();
            let printed = self.catalog.face(&object.card, 0)?;
            let dp = scalar(&face["power"]).saturating_sub(scalar(&printed["power"]));
            let dh = scalar(&face["hp"]).saturating_sub(scalar(&printed["hp"]));
            let patch = list(&setup["players"][&object.controller]["zones"][&object.zone])
                .into_iter()
                .find(|value| value["id"] == id)
                .unwrap_or(Value::Null);
            let attrs = &mut self.object_mut(&id)?.state;
            if patch["state"].get("power").is_none() {
                attrs.set_number(
                    ObjectNumber::Power,
                    attrs.number_or_zero(ObjectNumber::Power).saturating_add(dp),
                );
            }
            if patch["state"].get("hp").is_none() {
                attrs.set_number(
                    ObjectNumber::Hp,
                    attrs.number_or_zero(ObjectNumber::Hp).saturating_add(dh),
                );
            }
            if patch["state"].get("max_hp").is_none() {
                attrs.set_number(
                    ObjectNumber::MaxHp,
                    attrs.number_or_zero(ObjectNumber::MaxHp).saturating_add(dh),
                );
            }
        }
        Ok(())
    }

    fn initialize_history(&mut self, setup: &Value) -> Result<()> {
        let state = &mut *self.state;
        state.objects.update_where(
            |object| !object.state.has_number(ObjectNumber::AttacksThisTurn),
            |object| {
                if let Some(count) = state
                    .counters
                    .get(format!("{}.attacks", object.id).as_str())
                {
                    object
                        .state
                        .set_number(ObjectNumber::AttacksThisTurn, *count);
                }
            },
        );
        let semantic = &setup["semantic_state"];
        for key in [
            "continuous_effects",
            "used_this_turn",
            "pending_triggers",
            "delayed_triggers",
        ] {
            if semantic.get(key).is_some_and(|entries| {
                !entries.is_null() && !entries.as_array().is_some_and(Vec::is_empty)
            }) {
                return Err(EngineFailure::Unsupported(format!(
                    "fixture requires typed history for {key}"
                )));
            }
        }
        self.import_event_occurrences(semantic)
    }

    fn object(&self, object: impl Locate) -> Result<&Object> {
        let slot = object.slot(&self.state.objects)?;
        self.state
            .objects
            .at(slot)
            .ok_or_else(|| invalid("unknown object slot"))
    }

    fn object_snapshot(&self, object: impl Locate) -> Result<ObjectSnapshot> {
        let slot = object.slot(&self.state.objects)?;
        self.state
            .objects
            .snapshot(slot)
            .ok_or_else(|| invalid("unknown object slot"))
    }

    /// Finds an object once, so the queries that follow skip the identifier lookup.
    fn locate(&self, object: impl Locate) -> Result<ObjectSlot> {
        object.slot(&self.state.objects)
    }

    fn slot_id(&self, slot: ObjectSlot) -> Result<&str> {
        self.state
            .objects
            .id_at(slot)
            .ok_or_else(|| invalid("unknown object slot"))
    }
    fn object_mut(&mut self, id: &str) -> Result<&mut Object> {
        self.state
            .objects
            .get_mut(id)
            .ok_or_else(|| invalid(format!("unknown object: {id}")))
    }
    fn player(&self, seat: &str) -> Result<&Player> {
        Seat::parse(seat)
            .map(|seat| self.state.players.get(seat))
            .ok_or_else(|| invalid(format!("unknown seat: {seat}")))
    }

    fn player_mut(&mut self, seat: &str) -> Result<&mut Player> {
        Seat::parse(seat)
            .map(|seat| self.state.players.get_mut(seat))
            .ok_or_else(|| invalid(format!("unknown seat: {seat}")))
    }

    fn zone(&self, seat: &str, zone: &str) -> &[Member] {
        Seat::parse(seat)
            .zip(Zone::parse(zone))
            .and_then(|(seat, zone)| self.state.players.get(seat).zones.get(zone))
            .unwrap_or_default()
    }

    fn zone_mut(&mut self, seat: &str, zone: Zone) -> Result<&mut Vec<Member>> {
        Ok(self.player_mut(seat)?.zones.ensure(zone))
    }

    fn remove_zone_member(&mut self, seat: &str, zone: &str, id: &str) -> Result<()> {
        let zones = &mut self.player_mut(seat)?.zones;
        if let Some(items) = Zone::parse(zone).and_then(|zone| zones.get_mut(zone)) {
            items.retain(|item| item.id() != Some(id));
        }
        Ok(())
    }

    fn zone_ids(&self, seat: &str, zone: &str) -> impl DoubleEndedIterator<Item = &str> + Clone {
        self.zone(seat, zone).iter().filter_map(Member::id)
    }

    fn zone_slots(&self, seat: &str, zone: &str) -> impl Iterator<Item = Result<ObjectSlot>> {
        self.zone(seat, zone)
            .iter()
            .filter_map(|member| member.slot(&self.state.objects))
    }

    fn zone_ids_owned(&self, seat: &str, zone: &str) -> Vec<String> {
        self.zone_ids(seat, zone).map(str::to_owned).collect()
    }

    fn zone_count(&self, seat: &str, zone: &str) -> i64 {
        self.zone(seat, zone).iter().map(Member::count).sum()
    }
    fn object_printing_slot(&self, object: &Object) -> Option<PrintingSlot> {
        // Older saves carry the printing number; resolve the slot against their loaded catalogue.
        object
            .printing_slot
            .or_else(|| self.catalog.printing_slot(&object.card))
    }

    fn information_source(&self, object: impl Locate) -> Result<&Object> {
        Ok(self.information_source_for(self.object(object)?))
    }

    fn information_source_for<'game>(&'game self, object: &'game Object) -> &'game Object {
        object
            .state
            .evolved_with()
            .and_then(|evolved_id| self.state.objects.get(evolved_id))
            .unwrap_or(object)
    }
    fn physical_information_print(&self, id: &str) -> Result<(&str, usize)> {
        let (source, face) = self.physical_information_face(self.object(id)?)?;
        Ok((&source.card, face))
    }

    fn physical_information_face<'game>(
        &'game self,
        object: &'game Object,
    ) -> Result<(&'game Object, usize)> {
        let source = self.information_source_for(object);
        let face = usize::try_from(source.state.signed_face_or_front()).map_err(invalid)?;
        Ok((source, face))
    }

    fn information_face<'game>(
        &'game self,
        object: &'game Object,
    ) -> Result<(&'game str, usize, Option<PrintingSlot>)> {
        if let Some(copied) = &object.copied_characteristics {
            return Ok((
                &copied.print.card,
                copied.print.face,
                self.catalog.printing_slot(&copied.print.card),
            ));
        }
        let (source, face) = self.physical_information_face(object)?;
        Ok((&source.card, face, self.object_printing_slot(source)))
    }

    fn face(&self, object: impl Locate) -> Result<&Value> {
        self.face_in(&self.catalog, object)
    }

    /// Borrows the face from a catalogue handle the caller holds, so it outlives mutable engine
    /// calls without copying the face's JSON.
    fn face_in<'catalog>(
        &self,
        catalog: &'catalog Catalog,
        object: impl Locate,
    ) -> Result<&'catalog Value> {
        let (card, face, slot) = self.information_face(self.object(object)?)?;
        catalog.face_at(slot, card, face)
    }

    fn printed_face(&self, object: &Object) -> Result<&PrintedFaceFacts> {
        let (card, face, slot) = self.information_face(object)?;
        self.catalog.printed_face(slot, card, face)
    }
    fn object_type(&self, object: impl Locate) -> Result<&str> {
        // Intern these spellings to reuse results without allocating owned type strings.
        const CACHEABLE_CARD_TYPES: [&str; 18] = [
            "フォロワー",
            "フォロワー・トークン",
            "フォロワー・エボルヴ",
            "フォロワー・アドバンス",
            "スペル",
            "スペル・トークン",
            "スペル・エボルヴ",
            "スペル・アドバンス",
            "アミュレット",
            "アミュレット・トークン",
            "アミュレット・エボルヴ",
            "クレスト",
            "クレスト・トークン",
            "イクイップメント・トークン",
            limit_break::TREASURE,
            "リーダー",
            "EP",
            "SEP",
        ];
        let slot = self.locate(object)?;
        let known = memoized(
            self,
            slot,
            |facts| &mut facts.object_type,
            || {
                self.current_object_type(slot).map(|kind| {
                    CACHEABLE_CARD_TYPES
                        .into_iter()
                        .find(|known| *known == kind)
                })
            },
        )?;
        known.map_or_else(|| self.current_object_type(slot), Ok)
    }

    fn current_object_type(&self, slot: ObjectSlot) -> Result<&str> {
        if let Some(kind) = self.internal_effective_kind(slot)? {
            return Ok(kind);
        }
        let object = self.object(slot)?;
        Ok(object
            .state
            .text(ObjectText::CardType)
            .unwrap_or(&self.printed_face(object)?.kind))
    }
    fn needs_validation(&self, object: &Object) -> bool {
        // Erased objects retain their identities for earlier effects, but cannot supply a rule
        // or require a printing to have been admitted by a hypothetical deck.
        self.replay.deal.is_none() || object.zone != "void"
    }

    fn objects_to_validate(&self) -> impl Iterator<Item = &Object> {
        self.state
            .objects
            .values()
            .filter(|object| self.needs_validation(object))
    }

    fn require_ability_sources(&self, query: impl fmt::Display) -> Result<()> {
        if self.card_runtime.is_empty() {
            return Ok(());
        }
        // Page proofs vouch for objects with an admitted front face; check only the rest.
        if memoized_source_availability(self, || {
            self.state
                .objects
                .unproven_sources(self.card_runtime.definitions())
                .filter(|object| self.needs_validation(object))
                .all(|object| self.require_object_abilities(object, "").is_ok())
        }) {
            return Ok(());
        }
        // Rescan in key order, so a failure names the same object and query as a full scan.
        // A subscription can originate outside the field.
        let query = format!("{query} active zones");
        for object in self.objects_to_validate() {
            self.require_object_abilities(object, &query)?;
        }
        Ok(())
    }

    fn reference(&self, id: &str, ability: &Value) -> Value {
        if ability["granted_reference"].is_object() {
            let mut reference = ability["granted_reference"].clone();
            reference["source"] = json!(id);
            return reference;
        }
        let mut value = json!({"source":id,"line":ability["line"]});
        if let Some(object) = self.state.objects.get(id)
            && let Some(evolved) = object
                .state
                .evolved_with()
                .and_then(|evolved_id| self.state.objects.get(evolved_id))
        {
            value["card"] = json!(evolved.card);
        }
        if let Some(source) = ability["granted_by"].as_str()
            && let Some(object) = self.state.objects.get(source)
        {
            value["card"] = json!(object.card);
        }
        for key in ["section", "rule", "face"] {
            if let Some(v) = ability.get(key) {
                value[key] = v.clone();
            }
        }
        value
    }
    fn active(&self) -> &'static str {
        self.state.turn.active().map_or("", Seat::name)
    }
    fn frame_for(&self, id: &str) -> Result<Frame> {
        Ok(Frame {
            source: id.into(),
            source_generation: Some(self.object(id)?.generation),
            controller: self.object(id)?.controller.clone(),
            ..Frame::default()
        })
    }
    pub(in crate::game) fn take_ir_epoch(&mut self, exhausted: &'static str) -> Result<u64> {
        let epoch = self.state.ir_epoch_mut();
        *epoch = epoch.checked_add(1).ok_or_else(|| invalid(exhausted))?;
        Ok(*epoch)
    }

    pub(in crate::game) fn raise_ir_epoch(&mut self, floor: u64) {
        let epoch = self.state.ir_epoch_mut();
        *epoch = (*epoch).max(floor);
    }

    pub(in crate::game) fn set_ir_epoch(&mut self, epoch: u64) {
        *self.state.ir_epoch_mut() = epoch;
    }

    pub(in crate::game) fn set_play_clock(&mut self, clock: u64) {
        *self.state.play_clock_mut() = clock;
    }

    fn bump(&mut self, key: &str, amount: i64) {
        let counters = Arc::make_mut(&mut self.state.counters);
        if let Some(value) = counters.get_mut(key) {
            *value = value.saturating_add(amount);
        } else {
            counters.insert(key.into(), 0_i64.saturating_add(amount));
        }
    }
    fn rule_node(&self, prefix: &str) -> Arc<str> {
        self.replay
            .node
            .clone()
            .unwrap_or_else(|| Arc::from(format!("{prefix}{}", self.state.next_decision)))
    }

    const fn group(&mut self) -> u64 {
        self.state.advance(Numbering::Group)
    }
}
