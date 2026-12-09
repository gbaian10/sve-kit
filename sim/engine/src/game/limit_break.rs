use super::{Frame, Game, Object};
use crate::Result;
use crate::game::object_state::{Flag, ObjectText};
use crate::game::object_table::Locate;
use crate::game::rule_event::RuleEvent;
use crate::ir::LimitBreakState;
use sve_battle_contract::observation::LimitBreakStage;

pub(super) const TREASURE: &str = "トレジャー・トークン";
pub(super) const FINAL_LIMIT_BREAK_POSSIBLE: &str = "final_limit_break_possible";
pub(super) const LIMIT_BREAK_COUNTER: &str = "limit_break";

const fn stage(final_break: bool) -> Flag {
    if final_break {
        Flag::FinalLimitBroken
    } else {
        Flag::LimitBroken
    }
}

impl Game {
    pub(super) fn treasure_abilities_inactive(&self, object: impl Locate) -> Result<bool> {
        let object = self.object(object)?;
        if object.zone == "ex" {
            return Ok(false);
        }
        let (card, face, slot) = self.information_face(object)?;
        Ok(self.catalog.face_kind(slot, card, face)? == TREASURE)
    }

    pub(super) fn is_limit_broken(&self, id: &str, final_break: bool) -> Result<bool> {
        Ok(self.object(id)?.zone == "field"
            && self
                .limit_break_materials(id)
                .any(|material| material.state.is(stage(final_break))))
    }

    pub(super) fn limit_break_stage(&self, id: &str) -> LimitBreakStage {
        let mut current = LimitBreakStage::None;
        for material in self.limit_break_materials(id) {
            if material.state.is(stage(true)) {
                return LimitBreakStage::Final;
            }
            if material.state.is(stage(false)) {
                current = LimitBreakStage::Broken;
            }
        }
        current
    }

    fn limit_break_materials(&self, id: &str) -> impl Iterator<Item = &Object> {
        self.state.objects.values().filter(move |material| {
            material.zone == "limit_break"
                && material.state.text(ObjectText::LimitBreakOf) == Some(id)
        })
    }

    pub(super) fn limit_break_condition(&self, id: &str, state: LimitBreakState) -> Result<bool> {
        match state {
            LimitBreakState::Normal => self.is_limit_broken(id, false),
            LimitBreakState::Final => self.is_limit_broken(id, true),
            LimitBreakState::FinalPossible => {
                Ok(self.keywords(id)?.contains(FINAL_LIMIT_BREAK_POSSIBLE))
            }
        }
    }

    pub(super) fn can_limit_break(&self, holder: &str, final_break: bool) -> Result<bool> {
        Ok(self.object(holder)?.zone == "field"
            && self.object_type(holder)?.contains("フォロワー")
            && !self.is_limit_broken(holder, final_break)?
            && (!final_break || self.keywords(holder)?.contains(FINAL_LIMIT_BREAK_POSSIBLE)))
    }

    pub(super) fn apply_limit_break(
        &mut self,
        holder: &str,
        material: &str,
        final_break: bool,
        timestamp: u64,
        frame: &Frame,
    ) -> Result<bool> {
        if self.object(material)?.zone == "ex" {
            self.move_objects(&[material.into()], "limit_break", None, None, frame)?;
            if self.object(material)?.zone != "limit_break" {
                return Ok(false);
            }
            self.object_mut(material)?
                .state
                .set_text(ObjectText::LimitBreakOf, holder);
        }
        self.object_mut(material)?
            .state
            .set_flag(stage(final_break), true);
        self.add_limit_break_bonus(holder, material, final_break, timestamp)?;
        let controller = &self.object(holder)?.controller;
        self.bump(&format!("{controller}.{LIMIT_BREAK_COUNTER}"), 1);
        let group = self.group();
        let player_step = self.emit(
            &RuleEvent::LimitBreak {
                object: holder,
                material,
                final_break,
            },
            &frame.cause,
            group,
        );
        self.player_step_actor(&player_step, &frame.controller);
        Ok(true)
    }

    pub(super) fn initialize_limit_breaks(&mut self) -> Result<()> {
        let materials = self
            .state
            .objects
            .values()
            .filter(|material| material.zone == "limit_break")
            .cloned()
            .collect::<Vec<_>>();
        for material in materials {
            let Some(holder) = material.state.text(ObjectText::LimitBreakOf) else {
                continue;
            };
            if self
                .state
                .objects
                .get(holder)
                .is_some_and(|object| object.zone == "field")
            {
                for final_break in [false, true] {
                    if material.state.is(stage(final_break)) {
                        self.add_limit_break_bonus(holder, &material.id, final_break, 0)?;
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn remove_limit_break_bonus(&mut self, material: &Object) -> Result<()> {
        if let Some(holder) = material.state.text(ObjectText::LimitBreakOf)
            && self
                .state
                .objects
                .get(holder)
                .is_some_and(|object| object.zone == "field")
        {
            self.remove_limit_break_modifiers(holder, &material.id)?;
        }
        Ok(())
    }
}
