#![expect(
    clippy::indexing_slicing,
    reason = "Opening flow is a constructed, serializable protocol state."
)]
use super::legal::permutations;
use super::turn_state::{Flow, OpeningFlow, OpeningStage, TurnPhase};
use super::{Frame, Game, Member, Pp, Seat, Zone, list, string};
use crate::game::object_state::Flag;
use crate::game::rule_event::{EventCause, Location, RuleEvent};
use crate::ir::Position;
use crate::{EngineFailure, Result, invalid};
use alloc::collections::{BTreeMap, VecDeque};
use serde_json::{Value, json};

impl Game {
    pub(super) fn prepare_opening(setup: &Value) -> Value {
        let mut position = setup.clone();
        if setup["pregame"] != true {
            return position;
        }
        position["history"] = json!("none");
        position["turn"] =
            json!({"active":"P1","phase":"pregame","elapsed_turns":{"P1":0_i64,"P2":0_i64}});
        for seat in ["P1", "P2"] {
            position["players"][seat]["zones"] = json!({"deck":setup["players"][seat]["deck_list"],"evolve_deck":setup["players"][seat]["evolve_deck_list"]});
            position["players"][seat]["pp"] = json!({"current":0_i64,"max":0_i64});
            position["players"][seat]["leader"]["life"] = json!(20_i64);
        }
        position
    }

    pub(in crate::game) fn initialize_opening(&mut self) -> Result<()> {
        let mut queue = VecDeque::new();
        for viewer in Seat::ALL {
            let seat = viewer.name();
            let player = self.player(seat)?;
            let start_selection = player.construction == "title"
                && self
                    .catalog
                    .rule_bindings
                    .capability(&player.title_code, "opening_start_amulet");
            let opening_resources = player.construction == "title"
                && self
                    .catalog
                    .rule_bindings
                    .capability(&player.title_code, "opening_ex_resource");
            if start_selection && !self.start_amulets(seat)?.is_empty() {
                queue.push_back(viewer);
                self.learn_members(seat, &self.start_amulets(seat)?, true)?;
            }
            if opening_resources {
                let frame = Frame {
                    controller: seat.into(),
                    cause: EventCause::rule("14.3.1.2"),
                    ..Frame::default()
                };
                for _ in 0_u8..5 {
                    let id = self.new_resource_object("lesson_item", seat)?;
                    self.move_objects(&[id], "ex", None, None, &frame)?;
                }
            }
        }
        let stage = if queue.is_empty() {
            OpeningStage::First
        } else {
            OpeningStage::Amulet
        };
        self.state.flow = Flow::Pregame(OpeningFlow {
            stage,
            queue: Some(queue),
            selections: Some(BTreeMap::new()),
        });
        if stage == OpeningStage::First {
            self.shuffle_opening_decks()?;
        }
        Ok(())
    }

    pub(in crate::game) fn start_amulets(&self, seat: &str) -> Result<Vec<String>> {
        let mut ids = Vec::new();
        for id in self.zone_ids(seat, "deck") {
            let start = match self.internal_start_amulet(id)? {
                Some(start) => start,
                None => self.keywords(id)?.contains("start_amulet"),
            };
            if start {
                ids.push(id.to_owned());
            }
        }
        Ok(ids)
    }

    pub(super) fn opening_actor(&self, opening: &OpeningFlow) -> Option<Seat> {
        match opening.stage {
            OpeningStage::Amulet => opening.queue.as_ref()?.front().copied(),
            OpeningStage::First => self.first_chooser(),
            OpeningStage::Mulligan { mulligan_by } => Some(mulligan_by),
        }
    }

    pub(super) fn opening_choices(&self) -> Result<Vec<Value>> {
        let opening = self
            .state
            .flow
            .opening()
            .ok_or_else(|| invalid("not in opening"))?;
        let seat = self
            .opening_actor(opening)
            .ok_or_else(|| invalid("missing opening actor"))?
            .name();
        Ok(match opening.stage {
            OpeningStage::Amulet => self
                .start_amulets(seat)?
                .into_iter()
                .map(|id| json!({"do":"choose-start-amulet","object":id}))
                .collect(),
            OpeningStage::First => ["P1", "P2"]
                .into_iter()
                .map(|first| json!({"do":"choose-first","first":first}))
                .collect(),
            OpeningStage::Mulligan { .. } => {
                let mut options = vec![json!({"do":"mulligan","redo":false})];
                for order in permutations(self.zone(seat, "hand")) {
                    options.push(json!({"do":"mulligan","redo":true,"order":order}));
                }
                options
            }
        })
    }

    pub(super) fn opening_decision(&mut self, decision: &Value) -> Result<bool> {
        if !self.opening_choices()?.iter().any(|choice| {
            choice.as_object().is_some_and(|fields| {
                fields
                    .iter()
                    .all(|(key, value)| decision.get(key) == Some(value))
            })
        }) {
            return Ok(false);
        }
        self.apply_opening_decision(decision)?;
        Ok(true)
    }

    pub(in crate::game) fn apply_opening_decision(&mut self, decision: &Value) -> Result<()> {
        let player =
            Seat::parse(string(&decision["by"])).ok_or_else(|| invalid("invalid opening actor"))?;
        let seat = player.name();
        match string(&decision["do"]) {
            "choose-start-amulet" => {
                let id = string(&decision["object"]);
                self.place_start_amulet(seat, id)?;
                let Flow::Pregame(opening) = &mut self.state.flow else {
                    return Err(invalid("not in opening"));
                };
                let queue = opening
                    .queue
                    .as_mut()
                    .ok_or_else(|| invalid("missing opening queue"))?;
                opening
                    .selections
                    .get_or_insert_with(BTreeMap::new)
                    .insert(player, id.into());
                queue.pop_front();
                if queue.is_empty() {
                    opening.stage = OpeningStage::First;
                    self.shuffle_opening_decks()?;
                }
            }
            "choose-first" => {
                let first = Seat::parse(string(&decision["first"]))
                    .ok_or_else(|| invalid("invalid first player"))?;
                self.state.turn.choose_first(first);
                self.record_player_opening(first.name(), None);
                for controller in ["P1", "P2"] {
                    let frame = Frame {
                        controller: controller.into(),
                        cause: EventCause::rule("6.2.1.7"),
                        ..Frame::default()
                    };
                    self.deal_opening(controller, &frame)?;
                }
                self.set_mulligan_actor(first)?;
            }
            "mulligan" => {
                let mut redrawn = 0;
                if decision["redo"] == true {
                    let frame = Frame {
                        controller: seat.into(),
                        cause: EventCause::rule("6.2.1.8"),
                        ..Frame::default()
                    };
                    let order = list(&decision["order"])
                        .iter()
                        .map(|id| string(id).into())
                        .collect::<Vec<_>>();
                    redrawn = i64::try_from(order.len()).map_err(invalid)?;
                    self.move_objects(&order, "deck", None, Some(Position::Bottom {}), &frame)?;
                    self.deal_opening(seat, &frame)?;
                }
                self.record_player_opening(seat, Some(redrawn));
                if self.state.turn.first_player() == Some(player) {
                    self.set_mulligan_actor(player.opponent())?;
                } else {
                    self.finish_opening()?;
                }
            }
            _ => return Err(invalid("unknown opening procedure")),
        }
        Ok(())
    }

    fn set_mulligan_actor(&mut self, player: Seat) -> Result<()> {
        let Flow::Pregame(opening) = &mut self.state.flow else {
            return Err(invalid("not in opening"));
        };
        opening.stage = OpeningStage::Mulligan {
            mulligan_by: player,
        };
        Ok(())
    }

    fn place_start_amulet(&mut self, seat: &str, id: &str) -> Result<()> {
        let player_before = self.player_movement_before(&[id.into()]);
        self.remove_zone_member(seat, "deck", id)?;
        let member = Member::placed(&self.state.objects, id);
        self.zone_mut(seat, Zone::Field)?.push(member);
        let object = self.object_mut(id)?;
        object.zone = "field".into();
        object.generation = object.generation.saturating_add(1);
        object.state.set_flag(Flag::PregameHidden, true);
        object.state.set_flag(Flag::FaceUp, false);
        self.learn(seat, id, true)?;
        let group = self.group();
        self.emit(
            &RuleEvent::Enter {
                object: id,
                from: Location {
                    controller: seat,
                    zone: "deck",
                },
                to: Location {
                    controller: seat,
                    zone: "field",
                },
                card: None,
                face_up: Some(false),
            },
            &EventCause::rule("14.4.3.1"),
            group,
        );
        self.player_movement_after(player_before);
        Ok(())
    }

    fn deal_opening(&mut self, seat: &str, frame: &Frame) -> Result<()> {
        let mut remaining = 4_i64;
        let mut ids = Vec::new();
        let mut unknown = 0_i64;
        let mut deck = Vec::new();
        for item in self.zone(seat, "deck") {
            if remaining == 0 {
                deck.push(item.clone());
                continue;
            }
            if let Some(id) = item.id() {
                ids.push(id.to_owned());
                remaining = remaining.saturating_sub(1);
            } else {
                let count = item.anonymous_count();
                let take = count.min(remaining);
                remaining = remaining.saturating_sub(take);
                unknown = unknown.saturating_add(take);
                if count > take {
                    deck.push(Member::Filler {
                        filler: u64::try_from(count.saturating_sub(take)).map_err(invalid)?,
                    });
                }
            }
        }
        if remaining > 0 {
            return Err(invalid("opening deck has fewer than four cards"));
        }
        self.move_objects(&ids, "hand", None, None, frame)?;
        *self.zone_mut(seat, Zone::Deck)? = deck;
        if unknown > 0 {
            self.zone_mut(seat, Zone::Hand)?.push(Member::Filler {
                filler: u64::try_from(unknown).map_err(invalid)?,
            });
        }
        Ok(())
    }

    fn finish_opening(&mut self) -> Result<()> {
        let first = self
            .state
            .turn
            .first_player()
            .ok_or_else(|| invalid("missing first player"))?;
        for seat in ["P1", "P2"] {
            let player = self.player_mut(seat)?;
            let starting_pp = i64::from(seat == first.name());
            player.pp = Pp::new(starting_pp, starting_pp);
            player.ep = if seat == first.name() { 0 } else { 3 };
            player.ep_capacity = player.ep;
            player.sep = 1;
            player.sep_available_from = Some(super::sep_unlock_turn(first.name(), seat));
            player.leader.set_life(20);
            let public = self.zone_ids_owned(seat, "field");
            for id in &public {
                self.object_mut(id)?
                    .state
                    .set_flag(Flag::PregameHidden, false);
                self.object_mut(id)?.state.set_flag(Flag::FaceUp, true);
            }
            self.learn_members("P1", &public, true)?;
            self.learn_members("P2", &public, true)?;
            self.record_player_opening_reveal(&public);
        }
        self.state.turn.set_elapsed(first, 1);
        self.state.turn.set_phase(TurnPhase::Main);
        self.record_player_turn_started();
        self.start_main()
    }

    fn shuffle_opening_decks(&mut self) -> Result<()> {
        fn multiset(items: &[Member]) -> (Vec<&str>, i64) {
            let mut ids = items.iter().filter_map(Member::id).collect::<Vec<_>>();
            ids.sort_unstable();
            let fillers = items.iter().map(Member::anonymous_count).sum::<i64>();
            (ids, fillers)
        }

        for seat in ["P1", "P2"] {
            let deck = self.zone(seat, "deck");
            let script = self.scripted_shuffle();
            if let Some(script) = script {
                if script["player"] != seat || script["zone"] != "deck" {
                    return Err(invalid("opening shuffle belongs to another zone"));
                }
                let result = list(&script["result"])
                    .into_iter()
                    .map(Member::from_legacy)
                    .collect::<Vec<_>>();
                if multiset(deck) != multiset(&result) {
                    return Err(invalid("opening shuffle changed the card multiset"));
                }
                *self.zone_mut(seat, Zone::Deck)? = result;
                self.state.random_index = self.state.random_index.saturating_add(1);
                let ids = self.zone_ids_owned(seat, "deck");
                let state = &mut *self.state;
                for knowledge in state.knowledge.values_mut() {
                    for id in &ids {
                        knowledge.forget_location(&state.objects, id);
                    }
                }
            } else {
                if deck.iter().any(|member| match member {
                    Member::Object(_) => false,
                    Member::Filler { .. } => true,
                    Member::Legacy(value) => value.is_object(),
                }) {
                    return Err(EngineFailure::Unsupported(
                        "anonymous pregame cards require a scripted shuffle".into(),
                    ));
                }
                self.shuffle(seat, &self.zone_ids_owned(seat, "deck"))?;
            }
        }
        Ok(())
    }
}
