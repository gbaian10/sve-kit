use super::{Frame, Game, Object, ObjectState, Seat, Zone, scalar};
use crate::catalog::PrintingSlot;
use crate::game::object_state::{Flag, ObjectNumber, ObjectText};
use crate::game::object_table::{Locate, ObjectSlot, ObjectSnapshot};
use crate::game::rule_event::{EventCause, Location, RuleEvent};
use crate::ir::{Position, SnapshotId};
use crate::{Result, invalid};
use alloc::borrow::Cow;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::sync::Arc;
use core::slice::from_ref;
use serde_json::{Value, json};

pub(super) enum MovementDestinations<'id> {
    One(&'id str, Zone),
    Batch(BTreeMap<&'id str, Zone>),
}

impl MovementDestinations<'_> {
    pub(super) fn get(&self, id: &str) -> Option<&Zone> {
        match self {
            Self::One(key, destination) => (*key == id).then_some(destination),
            Self::Batch(entries) => entries.get(id),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Attachment {
    Equipment,
    LimitBreak,
}

impl Attachment {
    pub(super) const fn zone(self) -> Zone {
        match self {
            Self::Equipment => Zone::Equipment,
            Self::LimitBreak => Zone::LimitBreak,
        }
    }

    pub(super) const fn link(self) -> ObjectText {
        match self {
            Self::Equipment => ObjectText::EquippedTo,
            Self::LimitBreak => ObjectText::LimitBreakOf,
        }
    }

    pub(super) const fn erasure_rule(self) -> &'static str {
        match self {
            Self::Equipment => "11.11.1",
            Self::LimitBreak => "11.12.1",
        }
    }

    pub(super) const fn controller_rule(self) -> &'static str {
        match self {
            Self::Equipment => "11.11.2",
            Self::LimitBreak => "11.12.2",
        }
    }
}

impl Game {
    pub(super) fn emit_zone_movement(
        &mut self,
        previous: &Object,
        controller: &str,
        destination: &str,
        position: Option<Position>,
        frame: &Frame,
        group: u64,
    ) {
        let id = &previous.id;
        let created = previous.zone == "void"
            && matches!(destination, "ex" | "equipment" | "cemetery" | "banish");
        let cause = frame
            .movement_rules
            .get(id)
            .map(|rule| EventCause::rule(rule));
        self.emit(
            &RuleEvent::Move {
                object: id,
                from: Location {
                    controller: &previous.controller,
                    zone: &previous.zone,
                },
                to: Location {
                    controller,
                    zone: destination,
                },
                position: position.filter(|_| destination == "deck"),
                creation_card: (created && previous.state.is(Flag::CreationPrintSelected))
                    .then_some(previous.card.as_str()),
                creation_source: created.then_some(frame.source.as_str()),
            },
            cause.as_ref().unwrap_or(&frame.cause),
            group,
        );
    }

    pub(super) fn change_posture(
        &mut self,
        ids: &[String],
        acted: bool,
        cause: &EventCause,
    ) -> Result<Vec<String>> {
        let before = SnapshotId(self.state.ir_epoch.value());
        let player_batch = self.player_event_mark();
        let group = self.group();
        let mut changed = Vec::new();
        for id in ids {
            if self.object(id)?.state.flag(Flag::Acted) != Some(acted) {
                self.object_mut(id)?.state.set_flag(Flag::Acted, acted);
                changed.push(self.object(id)?.clone());
                self.emit(&RuleEvent::Posture { object: id, acted }, cause, group);
            }
        }
        self.seal_player_event_batch(player_batch);
        self.internal_posture_events(&changed, acted, cause, before)?;
        if !changed.is_empty() {
            self.require_ability_sources(if acted {
                "event act subscriptions"
            } else {
                "event stand subscriptions"
            })?;
        }
        self.group();
        Ok(changed.into_iter().map(|object| object.id).collect())
    }

    pub(super) fn emit_banish_instruction(
        &mut self,
        movable: &[String],
        destinations: &MovementDestinations<'_>,
        frame: &Frame,
    ) -> Result<()> {
        if frame.values.get("banish_instruction") == Some(&json!(true)) {
            let group = self.group();
            for id in movable {
                if destinations
                    .get(id)
                    .is_some_and(|destination| *destination == Zone::Banish)
                    && !matches!(self.object(id)?.zone.as_str(), "banish" | "void")
                {
                    self.emit(
                        &RuleEvent::Banish {
                            object: id,
                            source: Some(&frame.source),
                        },
                        &frame.cause,
                        group,
                    );
                }
            }
        }
        Ok(())
    }

    pub(super) fn discard(&mut self, ids: &[String], frame: &Frame) -> Result<()> {
        let discarded = ids
            .iter()
            .filter_map(|id| self.state.objects.get(id))
            .filter(|object| object.zone == "hand")
            .cloned()
            .collect::<Vec<_>>();
        let hand_traits = discarded
            .iter()
            .map(|object| self.card_traits(&object.id).map(Cow::into_owned))
            .collect::<Result<Vec<_>>>()?;
        let group = self.group();
        for object in &discarded {
            self.internal_record_discard_history(&object.controller);
            self.emit(
                &RuleEvent::Discard {
                    player: &object.controller,
                    object: &object.id,
                },
                &frame.cause,
                group,
            );
        }
        if !discarded.is_empty() {
            self.require_ability_sources("event discard subscriptions")?;
        }
        let actual = discarded
            .iter()
            .map(|object| object.id.clone())
            .collect::<Vec<_>>();
        let player_mark = self.player_event_mark();
        self.move_objects(&actual, "cemetery", None, None, frame)?;
        for (previous, traits) in discarded.iter().zip(hand_traits) {
            if self.object(&previous.id)?.generation != previous.generation {
                self.internal_record_discard_traits(&previous.controller, traits);
            }
        }
        self.player_movement_method(
            player_mark,
            &actual,
            super::player::events::MovementMethod::Discard,
        );
        self.group();
        Ok(())
    }

    // Birth and evolution must disclose the selected face without learning a temporary face zero.
    pub(super) fn movement_face(previous: &Object, destination: &str) -> Result<usize> {
        let face = if previous.zone == "void"
            || (previous.zone == "evolve_deck" && destination == "evolution")
        {
            previous
                .state
                .face_ordinal()
                .ok_or_else(|| invalid("unknown movement face"))?
        } else {
            0
        };
        usize::try_from(face).map_err(invalid)
    }

    pub(super) fn moved_attributes(
        previous: &Object,
        printed: &Value,
        destination: &str,
    ) -> Result<ObjectState> {
        if matches!(previous.zone.as_str(), "ex" | "resolution")
            && matches!(destination, "resolution" | "field")
        {
            return Ok(previous.state.clone());
        }
        let face = Self::movement_face(previous, destination)?;
        let acted = destination == "field" && previous.state.is(Flag::Acted);
        let mut state = ObjectState::new(face, scalar(&printed["power"]), scalar(&printed["hp"]))?;
        state.set_flag(Flag::Acted, acted);
        state.set_number(ObjectNumber::AttacksThisTurn, 0);
        if destination == "banish" {
            state.set_flag(Flag::FaceUp, true);
        }
        Ok(state)
    }

    pub(super) fn single_rules_name_matches_role(&self, id: &str, role: &str) -> Result<bool> {
        self.catalog
            .rule_bindings
            .matches_resource(role, &[self.card_name(id)?])
    }

    pub(super) fn card_matches_resource(&self, id: &str, role: &str) -> Result<bool> {
        Ok(self.single_rules_name_matches_role(id, role)?
            || self
                .catalog
                .rule_bindings
                .matches_resource(role, &self.card_names(id)?)?)
    }

    pub(super) fn card_names(&self, id: impl Locate) -> Result<Vec<String>> {
        let slot = self.locate(id)?;
        let (card, face, printing) = self.information_face(self.object(slot)?)?;
        self.card_names_for_print(slot, card, face, printing)
    }

    /// `card_names`, sharing the printed rules name when no alias adds a name.
    pub(super) fn card_name_list(&self, id: impl Locate) -> Result<Arc<[String]>> {
        let slot = self.locate(id)?;
        let object = self.object(slot)?;
        let (card, face, printing) = self.information_face(object)?;
        let rules = self.catalog.rules_name_list_at(printing, card, face)?;
        let [rules_name] = &**rules;
        if !self.card_runtime.is_empty()
            && self
                .internal_printed_name_aliases(card, face, printing, object.zone == "field")?
                .any(|alias| rules_name != alias)
        {
            return self
                .card_names_for_print(slot, card, face, printing)
                .map(Arc::from);
        }
        Ok(Arc::<[String; 1]>::clone(rules))
    }

    pub(super) fn card_names_for_print(
        &self,
        id: impl Locate,
        card: &str,
        face: usize,
        printing: Option<PrintingSlot>,
    ) -> Result<Vec<String>> {
        let object = self.object(id)?;
        let mut names = self.printed_card_names(card, face, printing, &object.zone)?;
        if object.state.is(Flag::Silenced) || self.internal_suppresses_printed(id, card, face) {
            names.truncate(1);
        }
        Ok(names)
    }

    pub(super) fn card_name_matches(
        &self,
        id: impl Locate,
        predicate: impl Fn(&str) -> bool,
    ) -> Result<bool> {
        let slot = self.locate(id)?;
        let (card, face, printing) = self.information_face(self.object(slot)?)?;
        self.card_name_matches_print(slot, card, face, printing, predicate)
    }

    pub(super) fn card_name_matches_print(
        &self,
        id: impl Locate,
        card: &str,
        face: usize,
        printing: Option<PrintingSlot>,
        predicate: impl Fn(&str) -> bool,
    ) -> Result<bool> {
        // An additional name cannot invalidate a match already proven by the printed name.
        if predicate(self.catalog.rules_name_at(printing, card, face)?) {
            return Ok(true);
        }
        Ok(self
            .card_names_for_print(id, card, face, printing)?
            .iter()
            .any(|name| predicate(name)))
    }

    pub(super) fn printed_card_names(
        &self,
        card: &str,
        face: usize,
        printing: Option<PrintingSlot>,
        zone: &str,
    ) -> Result<Vec<String>> {
        let mut names = vec![self.catalog.rules_name_at(printing, card, face)?.to_owned()];
        if !self.card_runtime.is_empty() {
            for alias in
                self.internal_printed_name_aliases(card, face, printing, zone == "field")?
            {
                if !names.iter().any(|name| name == alias) {
                    names.push(alias.to_owned());
                }
            }
        }
        Ok(names)
    }

    pub(super) fn field_ids(&self) -> Vec<String> {
        self.field_members().map(str::to_owned).collect()
    }

    pub(super) fn field_members(&self) -> impl Iterator<Item = &str> {
        Seat::ALL
            .into_iter()
            .flat_map(|seat| self.zone_ids(seat.name(), "field"))
    }

    /// Provider resolution and its first error depend on field member order.
    pub(super) fn field_slots(&self) -> impl Iterator<Item = Result<ObjectSlot>> {
        Seat::ALL
            .into_iter()
            .flat_map(|seat| self.zone_slots(seat.name(), "field"))
    }

    pub(super) fn card_name(&self, id: &str) -> Result<String> {
        let (card, face, printing) = self.information_face(self.object(id)?)?;
        self.catalog
            .rules_name_at(printing, card, face)
            .map(str::to_owned)
    }

    pub(super) fn movement_destinations<'id>(
        &mut self,
        ids: &'id [String],
        zone: &str,
        frame: &Frame,
    ) -> Result<MovementDestinations<'id>> {
        let requested = Zone::parse(zone).ok_or_else(|| invalid("unknown movement zone"))?;
        let mut destinations = BTreeMap::new();
        let group = self.group();
        for id in ids {
            self.require_ability_sources("movement replacement")?;
            let destination = if self.internal_banish_replaces_move(id, zone)? {
                Zone::Banish
            } else {
                requested
            };
            if destination != requested {
                self.emit(
                    &RuleEvent::Replacement {
                        object: id,
                        original: if frame.values.get("paying_cost") == Some(&json!(true))
                            && id == &frame.source
                        {
                            "これを墓場に置く"
                        } else {
                            "場から墓場に置く"
                        },
                        replacement: "消滅させる",
                    },
                    &frame.cause,
                    group,
                );
                if destination == Zone::Banish {
                    self.emit(
                        &RuleEvent::Banish {
                            object: id,
                            source: None,
                        },
                        &frame.cause,
                        group,
                    );
                }
            }
            if ids.len() == 1 {
                return Ok(MovementDestinations::One(id, destination));
            }
            destinations.insert(id.as_str(), destination);
        }
        Ok(MovementDestinations::Batch(destinations))
    }

    pub(super) fn return_advances(&mut self, ids: &[String]) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let frame = Frame {
            cause: EventCause::rule("9.2.2"),
            ..Frame::default()
        };
        self.move_objects(ids, "evolve_deck", None, None, &frame)?;
        for id in ids {
            self.object_mut(id)?.state.set_flag(Flag::FaceUp, true);
        }
        for seat in ["P1", "P2"] {
            self.learn_members(seat, ids, true)?;
        }
        Ok(())
    }

    pub(super) fn attach_equipment(
        &mut self,
        holder: &str,
        equipment: &str,
        frame: &Frame,
    ) -> Result<()> {
        if self.object(holder)?.zone != "field"
            || !self.object_type(holder)?.contains("フォロワー")
            || self.object(equipment)?.zone != "equipment"
            || self.object_type(equipment)? != "イクイップメント・トークン"
        {
            return Err(invalid("equipment attachment endpoints"));
        }
        self.object_mut(equipment)?
            .state
            .set_text(ObjectText::EquippedTo, holder);
        let group = self.group();
        let player_step = self.emit(
            &RuleEvent::Equip {
                object: holder,
                equipment,
            },
            &frame.cause,
            group,
        );
        self.player_step_actor(&player_step, &frame.controller);
        Ok(())
    }

    pub(super) fn erase_attachment(&mut self, id: &str, kind: Attachment) -> Result<()> {
        let player_subject = self.player_subject_before(id);
        let object = self.object(id)?.clone();
        let generation = object
            .generation
            .checked_add(1)
            .ok_or_else(|| invalid("attachment generation exhausted"))?;
        self.remove_zone_member(&object.controller, kind.zone().name(), id)?;
        let attachment = self.object_mut(id)?;
        attachment.zone = "void".into();
        attachment.generation = generation;
        attachment.state.clear_text_to_null(kind.link());
        let group = self.group();
        let player_step = self.emit(
            &RuleEvent::Erase { object: id },
            &EventCause::rule(kind.erasure_rule()),
            group,
        );
        self.player_subject_after(&player_step, player_subject);
        Ok(())
    }

    pub(super) fn release_links(
        &mut self,
        leaving: &[ObjectSnapshot],
        frame: &Frame,
    ) -> Result<()> {
        let mut resources = BTreeSet::new();
        let mut attachments = BTreeSet::new();
        for object in leaving {
            if let Some(evolve) = object.state.evolved_with() {
                resources.insert(evolve.to_owned());
            }
            if let Some(links) = object.state.links() {
                for linked_ids in links.values() {
                    if let Some(members) = linked_ids.members() {
                        resources.extend(members.flatten().map(str::to_owned));
                    }
                }
            }
            for kind in [Attachment::Equipment, Attachment::LimitBreak] {
                attachments.extend(
                    self.state
                        .objects
                        .values()
                        .filter(|item| {
                            item.zone == kind.zone().name()
                                && item.state.text(kind.link()) == Some(object.id.as_str())
                        })
                        .map(|item| (kind, item.id.clone())),
                );
            }
        }
        for id in resources {
            let rule = match self.object(&id)?.zone.as_str() {
                "evolution" => "11.6.1",
                "race" => "11.8.1",
                "drive" => "11.10.1",
                _ => continue,
            };
            let mut rule_frame = frame.clone();
            rule_frame.cause = EventCause::rule(rule);
            self.move_objects(from_ref(&id), "evolve_deck", None, None, &rule_frame)?;
            self.object_mut(&id)?.state.set_flag(Flag::FaceUp, true);
        }
        for (kind, id) in attachments {
            self.erase_attachment(&id, kind)?;
        }
        Ok(())
    }
}
