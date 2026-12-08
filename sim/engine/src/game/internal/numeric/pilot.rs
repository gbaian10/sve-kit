//! Printed amulets become followers for one turn without changing physical identity.

use super::{EffectEnd, Execution, Game, InstructionOutcome, NumericState, Result, unsupported};
use crate::game::object_state::{ObjectNumber, ObjectText};
use crate::game::player::Viewer;
use crate::game::player::observation::InstalledEffect;
use crate::ir::{Action, BoxPilotMode, DurationEnd, Instruction, ObjectOperand, TimeAnchor};
use alloc::sync::Arc;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct State {
    origin_record: super::super::observation::EffectOrigin,
    end: EffectEnd,
    kind: Option<Value>,
    attack: Value,
    life: Value,
    maximum: Value,
    damage: Value,
}

pub(in crate::game::internal) fn check_action(action: &Action) -> Result<()> {
    if let Action::BoxPilot { subject, mode } = action {
        let BoxPilotMode::Pilot { duration } = mode else {
            return super::super::ability_suppression::check_box(action);
        };
        if *subject != (ObjectOperand::SourceHolder {})
            || duration.end != (DurationEnd::CurrentTurnEnd {})
            || duration.anchor != (TimeAnchor::Installation {})
            || duration.usage.is_some()
            || !duration.intervals.is_empty()
        {
            return Err(unsupported("pilot source holder until current turn end"));
        }
    }
    Ok(())
}

impl Game {
    pub(in crate::game::internal) fn internal_pilot(
        &mut self,
        execution: &mut Execution,
        instruction: &Instruction,
    ) -> Result<()> {
        check_action(&instruction.action)?;
        let Action::BoxPilot {
            subject,
            mode: BoxPilotMode::Pilot { duration },
        } = &instruction.action
        else {
            return Err(unsupported("pilot instruction"));
        };
        let end = EffectEnd::at(self, execution, &duration.end)?;
        let subject = execution.object(self, subject)?;
        let id = execution.object_id(subject)?.to_owned();
        let object = self.object(&id)?;
        let mut piloted = vec![];
        let kind = self.object_type(&id)?.to_owned();
        if object.generation == subject.generation.0
            && object.zone == "field"
            && matches!(kind.as_str(), "アミュレット" | "アミュレット・トークン")
        {
            let printed = self.face(&id)?;
            if let (Some(attack), Some(life)) = (
                printed_number(&printed["power"]),
                printed_number(&printed["hp"]),
            ) {
                if self.numeric_state(&id).is_some() {
                    return Err(unsupported("pilot would replace a live numeric base"));
                }
                let prior = State {
                    origin_record: super::super::observation::EffectOrigin::capture(
                        self,
                        execution,
                        &instruction.source,
                    )?,
                    end,
                    kind: object.state.legacy_text(ObjectText::CardType),
                    attack: object.state.legacy_number(ObjectNumber::Power),
                    life: object.state.legacy_number(ObjectNumber::Hp),
                    maximum: object.state.legacy_number(ObjectNumber::MaxHp),
                    damage: object.state.legacy_number(ObjectNumber::Damage),
                };
                let state = NumericState {
                    generation: object.generation,
                    attack,
                    life,
                    effects: vec![],
                    pilot: Some(prior),
                };
                Arc::make_mut(&mut self.state.ir_numeric).insert(id.clone(), state);
                let holder = self.object_mut(&id)?;
                holder.state.set_text(
                    ObjectText::CardType,
                    if kind == "アミュレット・トークン" {
                        "フォロワー・トークン"
                    } else {
                        "フォロワー"
                    },
                );
                holder.state.set_number(ObjectNumber::Damage, 0_i64);
                self.internal_numeric_cache(&id, (attack, life, life))?;
                piloted.push(subject);
            }
        }
        execution
            .receipts
            .insert(instruction.receipt, InstructionOutcome::Piloted(piloted));
        Ok(())
    }

    pub(super) fn internal_pilot_end_turn(&mut self, turn: u64) -> Result<()> {
        let expired = self
            .state
            .ir_numeric
            .iter()
            .filter_map(|(id, state)| {
                state
                    .pilot
                    .as_ref()
                    .filter(|pilot| pilot.end == EffectEnd::Turn(turn))
                    .map(|pilot| (id.clone(), state.generation, pilot.clone()))
            })
            .collect::<Vec<_>>();
        for (id, generation, pilot) in expired {
            if self.object(&id)?.generation == generation {
                let object = self.object_mut(&id)?;
                if pilot.kind.is_none() && !object.state.is_object() {
                    return Err(super::invalid("object state is not a map"));
                }
                object
                    .state
                    .set_legacy_text(ObjectText::CardType, pilot.kind);
                for (key, value) in [
                    (ObjectNumber::Power, pilot.attack),
                    (ObjectNumber::Hp, pilot.life),
                    (ObjectNumber::MaxHp, pilot.maximum),
                    (ObjectNumber::Damage, pilot.damage),
                ] {
                    object.state.set_legacy_number(key, value);
                }
            }
            // CR 5.32 / Q1583: the next pilot starts from printed values, including life.
            if self.state.ir_numeric.contains_key(&id) {
                Arc::make_mut(&mut self.state.ir_numeric).remove(&id);
            }
        }
        Ok(())
    }
}

fn printed_number(value: &Value) -> Option<i64> {
    value.as_i64().or_else(|| value.as_str()?.parse().ok())
}

impl State {
    pub(super) fn observed(&self, game: &Game, perspective: Viewer) -> Result<InstalledEffect> {
        use crate::game::player::observation::InstalledChange;
        Ok(InstalledEffect {
            source: self.origin_record.observed(game, perspective),
            expires: self.end.observed()?,
            main_live: true,
            intervals: vec![],
            active: true,
            change: InstalledChange::Pilot,
        })
    }
}
