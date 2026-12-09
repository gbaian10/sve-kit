use crate::game::object_state::{Flag, ObjectNumber};
use crate::game::rule_event::{EventCause, RuleEvent};
use alloc::collections::BTreeMap;
use serde_json::json;

use super::movement::Attachment;
use super::{Frame, Game};
use crate::{EngineFailure, Result};

impl Game {
    pub(super) fn clean_attachment_rules(&mut self) -> Result<bool> {
        let equipment_changed = self.clean_attachments(Attachment::Equipment)?;
        let limit_break_changed = self.clean_attachments(Attachment::LimitBreak)?;
        Ok(equipment_changed || limit_break_changed)
    }

    fn clean_attachments(&mut self, kind: Attachment) -> Result<bool> {
        let zone = kind.zone();
        let attachments = self
            .state
            .objects
            .values()
            .filter(|object| object.zone == zone.name())
            .cloned()
            .collect::<Vec<_>>();
        let mut changed = false;
        for object in attachments {
            let holder = object
                .state
                .text(kind.link())
                .and_then(|id| self.state.objects.get(id))
                .filter(|holder| holder.zone == "field");
            let Some(controller) = holder.map(|holder| holder.controller.clone()) else {
                self.erase_attachment(&object.id, kind)?;
                changed = true;
                continue;
            };
            if controller != object.controller {
                self.remove_zone_member(&object.controller, zone.name(), &object.id)?;
                let member = super::Member::placed(&self.state.objects, &object.id);
                self.zone_mut(&controller, zone)?.push(member);
                self.object_mut(&object.id)?
                    .controller
                    .clone_from(&controller);
                let group = self.group();
                self.emit(
                    &RuleEvent::Control {
                        object: &object.id,
                        from: &object.controller,
                        to: &controller,
                    },
                    &EventCause::rule(kind.controller_rule()),
                    group,
                );
                changed = true;
            }
        }
        Ok(changed)
    }

    pub(super) fn clean_field_rules(&mut self) -> Result<bool> {
        let mut previous = Vec::new();
        let mut rules = BTreeMap::new();
        let mut destroyed = Vec::new();
        // Collected first: the loop writes objects but never a zone list.
        let slots: Vec<_> = self.field_slots().collect();
        for slot in slots {
            let slot = slot?;
            let state = &self.object(slot)?.state;
            let (stack_counter, depleted, bane) = (
                state.counter_or_zero("stack_counter"),
                state.number_or_zero(ObjectNumber::Hp) <= 0,
                state.is(Flag::BaneDamaged),
            );
            let empty_stack = self.keywords(slot)?.contains("stack") && stack_counter <= 0;
            let destroy = self.object_type(slot)?.contains("フォロワー")
                && (depleted
                    || (bane && !self.restricted(self.slot_id(slot)?, "ability_destroy")?));
            // Only a removed object is compared afterwards, so only it is copied.
            if empty_stack || destroy {
                previous.push(self.object(slot)?.clone());
            }
            if bane {
                let id = self.slot_id(slot)?.to_owned();
                self.object_mut(&id)?
                    .state
                    .set_flag(Flag::BaneDamaged, false);
            }
            if !(empty_stack || destroy) {
                continue;
            }
            let id = self.slot_id(slot)?.to_owned();
            if destroy {
                destroyed.push((id.clone(), if depleted { "11.3.1" } else { "11.3.2" }));
            }
            rules.insert(
                id,
                if empty_stack {
                    "11.7.1"
                } else if depleted {
                    "11.3.1"
                } else {
                    "11.3.2"
                },
            );
        }
        if previous.is_empty() {
            return Ok(false);
        }
        let player_batch = self.player_event_mark();
        let group = self.group();
        let destroyed_subjects = destroyed
            .iter()
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        for (id, rule) in destroyed {
            self.emit(
                &RuleEvent::Destroy {
                    object: &id,
                    source: None,
                },
                &EventCause::rule(rule),
                group,
            );
        }
        self.seal_player_event_batch(player_batch);
        let mut frame = Frame {
            cause: EventCause::rule("11"),
            ..Frame::default()
        };
        frame.movement_rules = rules;
        frame
            .values
            .insert("destroyed_subjects".into(), json!(destroyed_subjects));
        let ids = previous
            .iter()
            .map(|object| object.id.clone())
            .collect::<Vec<_>>();
        let player_movement = self.player_event_mark();
        self.move_objects(&ids, "cemetery", None, None, &frame)?;
        self.player_movement_method(
            player_movement,
            &destroyed_subjects,
            super::player::events::MovementMethod::RuleDestroy,
        );
        if previous.iter().all(|before| {
            self.state.objects.get(&before.id).is_some_and(|after| {
                after.zone == before.zone
                    && after.generation == before.generation
                    && after.state.counters_match(&before.state)
            })
        }) {
            return Err(EngineFailure::Unsupported(
                "state-based field cleanup made no progress".into(),
            ));
        }
        Ok(true)
    }
}
