use crate::game::object_state::Flag;
use crate::game::rule_event::{EventCause, Location, RuleEvent};

use super::Game;
use crate::Result;

impl Game {
    pub(super) fn change_face_up(
        &mut self,
        id: &str,
        face_up: bool,
        cause: &EventCause,
    ) -> Result<()> {
        let player_subject = self.player_subject_before(id);
        self.object_mut(id)?.state.set_flag(Flag::FaceUp, face_up);
        let object = self.object(id)?;
        if object.zone == "evolve_deck" {
            let controller = object.controller.clone();
            if face_up {
                for viewer in ["P1", "P2"] {
                    self.learn(viewer, id, true)?;
                }
            } else {
                let state = &mut *self.state;
                for (viewer, knowledge) in state.knowledge.iter_mut() {
                    if viewer.name() != controller {
                        knowledge.forget_location(&state.objects, id);
                    }
                }
            }
        }
        let group = self.group();
        let player_step = self.emit(
            &RuleEvent::Facing {
                object: id,
                face_up,
            },
            cause,
            group,
        );
        if !face_up {
            self.player_subject_after(&player_step, player_subject);
        }
        Ok(())
    }

    pub(in crate::game) fn transfer_field_controller(
        &mut self,
        id: &str,
        controller: &str,
        cause: &EventCause,
        group: u64,
    ) -> Result<()> {
        let player_before = self.player_movement_before(&[id.into()]);
        let previous = self.object(id)?.clone();
        self.remove_zone_member(&previous.controller, "field", id)?;
        let member = super::Member::placed(&self.state.objects, id);
        self.zone_mut(controller, super::Zone::Field)?.push(member);
        let object = self.object_mut(id)?;
        object.controller = controller.into();
        // A previous evolution does not grant attack permission after control changes (Q534).
        object.state.set_flag(Flag::ControlChangedThisTurn, true);
        object.state.clear_flag(Flag::EvolvedAfterControlChange);
        self.emit(
            &RuleEvent::Move {
                object: id,
                from: Location {
                    controller: &previous.controller,
                    zone: "field",
                },
                to: Location {
                    controller,
                    zone: "field",
                },
                position: None,
                creation_card: None,
                creation_source: None,
            },
            cause,
            group,
        );
        self.player_movement_after(player_before);
        Ok(())
    }
}
