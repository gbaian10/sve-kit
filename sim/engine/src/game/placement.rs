#![expect(
    clippy::indexing_slicing,
    reason = "Validated JSON uses total read indexing; writes target constructed objects."
)]
use alloc::collections::BTreeMap;
use serde_json::Value;

use super::{Frame, Game, Member, Object, Seat, Zone, other};
use crate::game::movement::MovementDestinations;
use crate::game::object_table::ObjectSnapshot;
use crate::ir::Position;
use crate::{EngineFailure, Result, invalid};

pub(super) struct Placement {
    pub(super) previous: ObjectSnapshot,
    pub(super) destination: Zone,
    pub(super) controller: Seat,
    pub(super) changed: bool,
    position: Option<u64>,
}

fn position_of(items: &[Member], id: &str) -> Option<u64> {
    let mut offset = 0_u64;
    for item in items {
        if item.id() == Some(id) {
            return Some(offset);
        }
        offset = offset.saturating_add(item.width().unwrap_or_default());
    }
    None
}

fn insert_at(items: &mut Vec<Member>, member: Member, offset: u64) {
    let mut skipped = 0_u64;
    for index in 0..items.len() {
        let count = items[index].width().unwrap_or_default();
        if offset == skipped {
            items.insert(index, member);
            return;
        }
        if offset < skipped.saturating_add(count) {
            let before = offset.saturating_sub(skipped);
            items.splice(
                index..=index,
                [
                    Member::Filler {
                        filler: Some(before),
                    },
                    member,
                    Member::Filler {
                        filler: Some(count.saturating_sub(before)),
                    },
                ],
            );
            return;
        }
        skipped = skipped.saturating_add(count);
    }
    items.push(member);
}

impl Game {
    pub(super) fn placement_controller(
        object: &Object,
        destination: Zone,
        side: Option<&str>,
        frame: &Frame,
    ) -> Result<Seat> {
        let can_change_control = matches!(destination, Zone::Field | Zone::Ex | Zone::Resolution);
        let controller = if can_change_control
            && frame.values.get("owner_destination") != Some(&Value::Bool(true))
        {
            side.unwrap_or(&object.controller)
        } else {
            &object.owner
        };
        if can_change_control
            && object.zone == destination.name()
            && controller != object.controller
        {
            return Err(EngineFailure::Unsupported(
                "cross-player movement within one zone needs dedicated identity rules".into(),
            ));
        }
        Seat::parse(controller).ok_or_else(|| invalid(format!("unknown seat: {controller}")))
    }

    pub(super) fn conceal_placement_order(&mut self, plans: &[Placement], frame: &Frame) {
        for owner in Seat::ALL {
            let hidden = plans
                .iter()
                .filter(|plan| plan.destination == Zone::Deck && plan.controller == owner)
                .collect::<Vec<_>>();
            if hidden.len() < 2 {
                continue;
            }
            let chooser = frame
                .values
                .get("placement_order_by")
                .and_then(Value::as_str)
                .unwrap_or_else(|| owner.name());
            let state = &mut *self.state;
            if let Some(knowledge) = state.knowledge.get_mut(other(chooser)) {
                for plan in hidden {
                    knowledge.forget_location(&state.objects, &plan.previous.id);
                }
            }
        }
    }

    pub(super) fn object_position(&self, id: &str) -> Result<Option<u64>> {
        let object = self.object(id)?;
        Ok(position_of(self.zone(&object.controller, &object.zone), id))
    }

    pub(super) fn place_zone_batch(
        &mut self,
        ids: &[String],
        destinations: &MovementDestinations<'_>,
        side: Option<&str>,
        position: Option<Position>,
        frame: &Frame,
    ) -> Result<Vec<Placement>> {
        let mut plans = Vec::new();
        for id in ids {
            let previous = self.object_snapshot(id)?;
            let destination = destinations
                .get(id)
                .copied()
                .ok_or_else(|| invalid("missing movement destination"))?;
            let returning_form = position == Some(Position::Top {})
                && previous.zone == "evolution"
                && destination == Zone::EvolveDeck;
            if position.is_some() && destination != Zone::Deck && !returning_form {
                return Err(EngineFailure::Unsupported(
                    "ordered placement outside the deck".into(),
                ));
            }
            let controller = Self::placement_controller(&previous, destination, side, frame)?;
            let same_zone = previous.zone == destination.name();
            if same_zone && position.is_none() {
                continue;
            }
            let previous_position = if same_zone && previous.controller == controller.name() {
                position_of(self.zone(&previous.controller, &previous.zone), id)
            } else {
                None
            };
            plans.push(Placement {
                position: previous_position,
                previous,
                destination,
                controller,
                changed: true,
            });
        }
        for plan in &plans {
            self.remove_zone_member(
                &plan.previous.controller,
                &plan.previous.zone,
                &plan.previous.id,
            )?;
        }
        let mut offsets = BTreeMap::<(Seat, Zone), u64>::new();
        for plan in &plans {
            let member = Member::placed(&self.state.objects, &plan.previous.id);
            let items = self.zone_mut(plan.controller.name(), plan.destination)?;
            let index = match position {
                Some(Position::Top {}) => Some(0),
                Some(Position::Index { index }) => Some(index.0.get().saturating_sub(1)),
                Some(Position::Bottom {}) | None => None,
            };
            if let Some(index) = index {
                let added = offsets
                    .entry((plan.controller, plan.destination))
                    .or_default();
                let index = index.saturating_add(*added);
                insert_at(items, member, index);
                *added = added.saturating_add(1);
            } else {
                items.push(member);
            }
        }
        for plan in &mut plans {
            plan.changed = plan.previous.zone != plan.destination.name()
                || plan.previous.controller != plan.controller.name()
                || plan.position
                    != position_of(
                        self.zone(plan.controller.name(), plan.destination.name()),
                        &plan.previous.id,
                    );
        }
        Ok(plans)
    }
}
