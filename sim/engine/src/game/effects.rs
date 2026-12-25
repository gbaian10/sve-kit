#![expect(
    clippy::indexing_slicing,
    reason = "Validated JSON uses total read indexing; writes target constructed objects."
)]
use crate::game::object_state::{Flag, ObjectText};
use crate::game::object_table::ObjectSnapshot;
use crate::game::rule_event::{EventCause, Location, NumberChange, RuleEvent};
use crate::ir::{Position, SnapshotId};
use alloc::borrow::Cow;
use alloc::sync::Arc;
use core::slice::from_ref;
use serde_json::json;

use super::movement::MovementDestinations;
use super::placement::Placement;
use super::{Frame, Game, Member, Object, Seat, Zone, string};
use crate::{EngineFailure, Result, invalid};

#[derive(Clone, Copy)]
pub(super) enum RevealAccess {
    ExistingLocation,
    GrantLocation,
    PrivateLookChoice,
}

pub(super) fn token_erasure_zone(kind: &str, destination: &str) -> bool {
    match kind {
        "イクイップメント・トークン" => destination != "equipment",
        super::limit_break::TREASURE => !matches!(destination, "ex" | "limit_break"),
        "クレスト・トークン" => destination != "ex",
        "スペル・トークン" => !matches!(destination, "ex" | "resolution"),
        _ => kind.contains("トークン") && !matches!(destination, "field" | "ex" | "resolution"),
    }
}

impl Game {
    pub(super) fn move_objects(
        &mut self,
        ids: &[String],
        zone: &str,
        side: Option<&str>,
        position: Option<Position>,
        frame: &Frame,
    ) -> Result<()> {
        self.move_objects_with_play_grants(ids, zone, side, position, frame, false)
    }

    pub(super) fn move_playing_card(
        &mut self,
        holder: &str,
        zone: &str,
        frame: &Frame,
    ) -> Result<()> {
        self.move_objects_with_play_grants(
            &[holder.into()],
            zone,
            Some(&frame.controller),
            None,
            frame,
            true,
        )
    }

    pub(in crate::game) fn move_effect_playing_card(
        &mut self,
        holder: &str,
        controller: &str,
        destination: &str,
        frame: &Frame,
    ) -> Result<()> {
        self.move_objects_with_play_grants(
            &[holder.into()],
            destination,
            Some(controller),
            None,
            frame,
            destination == "field",
        )
    }

    fn commit_movement_grants(
        &mut self,
        id: &str,
        generation: u64,
        from: &str,
        destination: &str,
        carry_grants: bool,
    ) -> Result<()> {
        if carry_grants || (from == "ex" && destination == "field") {
            // Arriving characteristics and entry observers must see carried effects.
            self.internal_commit_rule_carry(id, generation)?;
        }
        Ok(())
    }

    fn rule_carry_movement_ready(
        &self,
        ids: &[String],
        destinations: &MovementDestinations<'_>,
        carry_grants: bool,
    ) -> Result<()> {
        for id in ids {
            if carry_grants
                || (self.object(id)?.zone == "ex"
                    && destinations
                        .get(id)
                        .is_some_and(|destination| *destination == Zone::Field))
            {
                self.internal_rule_carry_ready(id)?;
            }
        }
        Ok(())
    }

    fn check_departure_subscriptions(
        &self,
        leaving: &[ObjectSnapshot],
        destinations: &MovementDestinations<'_>,
    ) -> Result<()> {
        if !leaving.is_empty() {
            self.require_ability_sources("event leave subscriptions")?;
        }
        if leaving.iter().any(|object| {
            destinations
                .get(&object.id)
                .is_some_and(|destination| *destination == Zone::Cemetery)
        }) {
            self.require_ability_sources("event field_to_cemetery subscriptions")?;
        }
        Ok(())
    }

    fn apply_stack_replacements<'id>(
        &mut self,
        ids: &'id [String],
        zone: &str,
        frame: &Frame,
    ) -> Result<Cow<'id, [String]>> {
        let mut without_replacements: Option<Vec<String>> = None;
        for (index, id) in ids.iter().enumerate() {
            if self.stack_replaces_departure(id, zone)? {
                without_replacements
                    .get_or_insert_with(|| ids.iter().take(index).cloned().collect());
                let count = self.object(id)?.state.counter_or_zero("stack_counter");
                self.object_mut(id)?
                    .state
                    .set_counter("stack_counter", count.saturating_sub(1));
                let group = self.group();
                self.emit(
                    &RuleEvent::Replacement {
                        object: id,
                        original: "場を離れる（墓場に置く）",
                        replacement: "スタックカウンターを1個取り除き、場に残る",
                    },
                    &frame.cause,
                    group,
                );
                self.emit_counter_change(
                    id,
                    "stack_counter",
                    NumberChange {
                        before: count.into(),
                        after: count.saturating_sub(1).into(),
                        amount: -1,
                    },
                    &frame.cause,
                    group,
                );
                continue;
            }
            if let Some(movable) = &mut without_replacements {
                movable.push(id.clone());
            }
        }
        Ok(without_replacements.map_or(Cow::Borrowed(ids), Cow::Owned))
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Simultaneous leave snapshots, moves, token rules and entry triggers share one transaction."
    )]
    fn move_objects_with_play_grants(
        &mut self,
        ids: &[String],
        zone: &str,
        side: Option<&str>,
        position: Option<Position>,
        frame: &Frame,
        carry_grants: bool,
    ) -> Result<()> {
        let player_batch = self.player_event_mark();
        let movable = self.apply_stack_replacements(ids, zone, frame)?;
        let movable = movable.as_ref();
        let typed_entry_before = SnapshotId(self.state.ir_epoch.value());
        let destinations = self.movement_destinations(movable, zone, frame)?;
        self.rule_carry_movement_ready(movable, &destinations, carry_grants)?;
        self.emit_banish_instruction(movable, &destinations, frame)?;
        let leaving = if zone == "field" {
            Vec::new()
        } else {
            let objects = &self.state.objects;
            movable
                .iter()
                .filter_map(|id| {
                    let slot = objects.slot(id)?;
                    objects.at(slot).filter(|object| object.zone == "field")?;
                    objects.snapshot(slot)
                })
                .collect()
        };
        self.check_departure_subscriptions(&leaving, &destinations)?;
        let group = self.group();
        let mut learned: [Vec<&str>; 2] = Default::default();
        let mut entered = Vec::new();
        let mut erased = Vec::new();
        let mut advances = Vec::new();
        let ex_departures =
            self.internal_before_ex_departures(movable, typed_entry_before, frame)?;
        let typed_departures =
            self.internal_before_departures(movable, &destinations, side, frame)?;
        let departed_ex_observers = if zone == "ex" {
            self.internal_before_ex_entries(&leaving, &destinations, typed_entry_before)?
        } else {
            Vec::new()
        };
        let banish_zone = self.internal_before_banish_zone(movable, &destinations, frame)?;
        let player_before = self.player_movement_before(movable);
        let plans = self.place_zone_batch(movable, &destinations, side, position, frame)?;
        let catalog = Arc::clone(&self.catalog);
        for plan in &plans {
            if !plan.changed {
                continue;
            }
            let previous = &plan.previous;
            let id = &previous.id;
            let destination = plan.destination.name();
            let owner = plan.controller.name();
            let face = Self::movement_face(previous, destination)?;
            let initial_acted = destination == "field"
                && previous.zone != "field"
                && self.internal_entry_acted(&previous.card, face)?;
            let printed = catalog.face(&previous.card, face)?;
            let object = self.object_mut(id)?;
            object.zone = destination.into();
            if object.controller != owner {
                object.controller = owner.into();
            }
            if previous.zone != destination || previous.controller != owner {
                object.generation = object.generation.saturating_add(1);
                object.copied_characteristics = None;
                object.state = Self::moved_attributes(previous, printed, destination)?;
            }
            if previous.zone == "evolution"
                && destination == "evolve_deck"
                && position == Some(Position::Top {})
            {
                object.state.set_flag(Flag::FaceUp, true);
            }
            if destination == "field" {
                if initial_acted || frame.values.get("field_entry_acted") == Some(&json!(true)) {
                    object.state.set_flag(Flag::Acted, true);
                }
                object.state.set_flag(Flag::EnteredThisTurn, true);
                if previous.zone == "resolution" {
                    object
                        .state
                        .copy_text_or_null(&previous.state, ObjectText::EnteredFrom);
                    object.state.set_text(ObjectText::EnteredBy, "play");
                } else {
                    let origin = if matches!(
                        previous.zone.as_str(),
                        "hand" | "ex" | "cemetery" | "deck" | "evolve_deck"
                    ) {
                        previous.zone.as_str()
                    } else {
                        "other"
                    };
                    object.state.set_text(ObjectText::EnteredFrom, origin);
                    object.state.set_text(ObjectText::EnteredBy, "effect");
                }
                let card = (previous.zone != "void"
                    || previous.state.is(Flag::CreationPrintSelected))
                .then_some(previous.card.as_str());
                let event_id = self.emit(
                    &RuleEvent::Enter {
                        object: id,
                        from: Location {
                            controller: &previous.controller,
                            zone: &previous.zone,
                        },
                        to: Location {
                            controller: owner,
                            zone: "field",
                        },
                        card,
                        face_up: None,
                    },
                    &frame.cause,
                    group,
                );
                entered.push((self.object(id)?.clone(), EventCause::Event(event_id)));
            } else {
                self.emit_zone_movement(previous, owner, destination, position, frame, group);
            }
            self.commit_movement_grants(
                id,
                previous.generation,
                &previous.zone,
                destination,
                carry_grants,
            )?;
            if (previous.zone != destination || previous.controller != owner)
                && self.state.ir_ability_suppression.contains_key(id)
            {
                self.state.ir_ability_suppression.remove(id);
            }
            if previous.zone != destination || previous.controller != owner {
                let attacks = format!("{id}.attacks");
                if self
                    .state
                    .counters
                    .get(attacks.as_str())
                    .is_some_and(|count| *count != 0)
                {
                    Arc::make_mut(&mut self.state.counters).insert(attacks.into(), 0);
                }
            }
            self.collect_movement_knowledge(id, owner, destination, &mut learned);
            self.internal_record_lesson_history(id, previous, destination)?;
            if token_erasure_zone(string(&printed["card_type"]), destination) {
                erased.push(id.clone());
            }
            if string(&printed["card_type"]).contains("アドバンス")
                && !matches!(destination, "evolve_deck" | "field" | "ex" | "resolution")
            {
                advances.push(id.clone());
            }
        }
        for (viewer, members) in Seat::ALL.into_iter().zip(learned) {
            if !members.is_empty() {
                self.learn_members(viewer.name(), &members, true)?;
            }
        }
        for plan in &plans {
            if plan.changed && plan.previous.zone == "limit_break" {
                self.remove_limit_break_bonus(&plan.previous)?;
            }
        }
        self.internal_commit_departures(typed_departures)?;
        self.internal_numeric_cleanup()?;
        self.conceal_placement_order(&plans, frame);
        self.player_movement_after(player_before);
        self.seal_player_event_batch(player_batch);
        let erase_batch = self.player_event_mark();
        let erase_group = self.group();
        for id in erased {
            let player_subject = self.player_subject_before(&id);
            let object = self.object(&id)?.clone();
            self.remove_zone_member(&object.controller, &object.zone, &id)?;
            let token = self.object_mut(&id)?;
            token.zone = "void".into();
            // Erasure invalidates every earlier reference to the token (CR 9.1.3, 9.1.4.4).
            token.generation = token.generation.saturating_add(1);
            let player_step = self.emit(
                &RuleEvent::Erase { object: &id },
                &EventCause::rule("9.1.4.4"),
                erase_group,
            );
            self.player_subject_after(&player_step, player_subject);
        }
        self.seal_player_event_batch(erase_batch);
        self.return_advances(&advances)?;
        self.release_links(&leaving, frame)?;
        if plans
            .iter()
            .any(|plan| plan.changed && plan.destination == Zone::Ex)
        {
            self.require_ability_sources("event ex_enter subscriptions")?;
        }
        let ex_previous = plans
            .iter()
            .filter(|plan| {
                plan.changed
                    && plan.destination == Zone::Ex
                    && (plan.previous.zone != "ex"
                        || plan.previous.controller != plan.controller.name())
            })
            .map(|plan| &*plan.previous)
            .collect::<Vec<_>>();
        self.internal_ex_events(
            &ex_previous,
            &departed_ex_observers,
            typed_entry_before,
            frame,
        )?;
        let milled = plans
            .iter()
            .filter(|plan| {
                plan.changed && plan.previous.zone == "deck" && plan.destination == Zone::Cemetery
            })
            .map(|plan| &*plan.previous)
            .collect::<Vec<_>>();
        self.internal_mill_events(&milled, typed_entry_before, frame)?;
        let banished = plans
            .iter()
            .filter(|plan| {
                plan.changed && plan.destination == Zone::Banish && plan.previous.zone != "banish"
            })
            .map(|plan| plan.previous.id.clone())
            .collect::<Vec<_>>();
        self.internal_commit_banish_zone(banish_zone, &banished)?;
        if let Some(ex_departures) = ex_departures {
            let departed = plans
                .iter()
                .filter(|plan| plan.changed && plan.previous.zone == "ex")
                .map(|plan| {
                    (
                        &*plan.previous,
                        plan.destination.name(),
                        plan.controller.name(),
                    )
                })
                .collect::<Vec<_>>();
            self.internal_ex_departure_events(ex_departures, &departed, typed_entry_before, frame)?;
        }
        self.group();
        self.finish_field_entries(&plans, &entered, typed_entry_before, frame)
    }

    fn finish_field_entries(
        &mut self,
        plans: &[Placement],
        entered: &[(Object, EventCause)],
        typed_entry_before: SnapshotId,
        frame: &Frame,
    ) -> Result<()> {
        for (object, _) in entered {
            self.initialize_entry_counters(&object.id, frame)?;
        }
        let entry_previous = plans
            .iter()
            .filter(|plan| {
                plan.changed && plan.destination == Zone::Field && plan.previous.zone != "field"
            })
            .map(|plan| &*plan.previous)
            .collect::<Vec<_>>();
        self.internal_record_field_entry_methods(&entry_previous, frame)?;
        self.internal_field_events(
            &entry_previous,
            typed_entry_before,
            frame,
            #[cfg(feature = "runner")]
            entered,
        )?;
        for _ in entered {
            self.require_ability_sources("event enter subscriptions")?;
            self.group();
        }
        Ok(())
    }

    /// `method` states whether a rule or an effect instruction draws: the move itself looks
    /// the same, and nothing recorded later can tell the two apart.
    pub(super) fn draw(
        &mut self,
        seat: &str,
        frame: &Frame,
        method: super::player::events::MovementMethod,
    ) -> Result<Option<String>> {
        // "カードを引けない": the draw does not happen; it is not a failed draw either.
        if self.restricted(&format!("{seat}.leader"), "draw")? {
            return Ok(None);
        }
        let deck = self.zone(seat, "deck");
        let Some(top) = deck.first() else {
            self.state.draws_failed.insert(seat.into());
            return Ok(None);
        };
        let id = top
            .id()
            .ok_or_else(|| EngineFailure::Unsupported("a filler was observed by drawing".into()))?
            .to_owned();
        let generation = self.object(&id)?.generation;
        let player_mark = self.player_event_mark();
        self.move_objects(from_ref(&id), "hand", None, None, frame)?;
        let actual = self.object(&id)?;
        if actual.generation == generation || actual.zone != "hand" || actual.controller != seat {
            return Ok(None);
        }
        self.player_movement_method(player_mark, from_ref(&id), method);
        let group = self.group();
        self.emit(
            &RuleEvent::Draw {
                player: seat,
                object: &id,
            },
            &frame.cause,
            group,
        );
        Ok(Some(id))
    }

    fn collect_movement_knowledge<'id>(
        &self,
        id: &'id str,
        owner: &str,
        destination: &str,
        learned: &mut [Vec<&'id str>; 2],
    ) {
        for (viewer, members) in Seat::ALL.into_iter().zip(learned) {
            let viewer = viewer.name();
            if !matches!(destination, "hand" | "deck" | "evolve_deck")
                || (owner == viewer && destination == "hand")
                || self
                    .state
                    .knowledge
                    .get(viewer)
                    .is_some_and(|known| known.knows_location(&self.state.objects, id))
            {
                members.push(id);
            }
        }
    }

    pub(super) fn reveal(
        &mut self,
        ids: &[String],
        to: &str,
        frame: &Frame,
        access: RevealAccess,
    ) -> Result<()> {
        let player_batch = self.player_event_mark();
        let group = self.group();
        for seat in ["P1", "P2"] {
            if to == "all" || seat == to {
                self.learn_members(seat, ids, matches!(access, RevealAccess::GrantLocation))?;
            }
        }
        for id in ids {
            let step = self.emit(
                &RuleEvent::Reveal {
                    object: id,
                    to,
                    source: &frame.source,
                },
                &frame.cause,
                group,
            );
            if matches!(access, RevealAccess::PrivateLookChoice) {
                self.player_reveal_link_only(&step, &frame.controller);
            }
        }
        self.seal_player_event_batch(player_batch);
        Ok(())
    }

    pub(super) fn shuffle(&mut self, seat: &str, ids: &[String]) -> Result<()> {
        let deck = self.zone(seat, "deck");
        let indexes = deck
            .iter()
            .enumerate()
            .filter(|(_, value)| value.id().is_some_and(|id| ids.iter().any(|s| s == id)))
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        let mut selected = indexes
            .iter()
            .map(|&index| deck[index].clone())
            .collect::<Vec<_>>();
        let script = self.scripted_shuffle();
        if let Some(script) = script {
            if script["player"] != seat {
                return Err(invalid("scripted shuffle belongs to another player"));
            }
            let result: Vec<Member> =
                serde_json::from_value(script["result"].clone()).map_err(invalid)?;
            self.state.random_index = self.state.random_index.saturating_add(1);
            let mut before = selected.iter().filter_map(Member::id).collect::<Vec<_>>();
            before.sort_unstable();
            let mut after = result.iter().filter_map(Member::id).collect::<Vec<_>>();
            after.sort_unstable();
            if before != after || after.len() != result.len() {
                return Err(invalid("scripted shuffle is not a permutation"));
            }
            selected = result;
        } else {
            self.state.rng.shuffle(&mut selected);
        }
        let updated_deck = self.zone_mut(seat, Zone::Deck)?;
        for (index, value) in indexes.into_iter().zip(selected) {
            updated_deck[index] = value;
        }
        let state = &mut *self.state;
        for knowledge in state.knowledge.values_mut() {
            for id in ids {
                knowledge.forget_location(&state.objects, id);
            }
        }
        Ok(())
    }
}
