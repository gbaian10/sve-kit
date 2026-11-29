//! Direct leader life changes share the ordinary life mutation and trigger producer.

use super::{Execution, Fact, Game, InstructionOutcome, Result, invalid, seat_name, unsupported};
use crate::EngineFailure;
use crate::ir::{
    Action, Expr, Instruction, Int, LifeChangeEvent, NumericChange, PlayerId, PlayerRef, Quantity,
    QuantityUnit, SnapshotId,
};

impl Game {
    pub(in crate::game::internal) fn internal_check_life_payment(
        &self,
        controller: PlayerId,
        delta: i64,
    ) -> Result<i64> {
        let amount = delta
            .checked_neg()
            .ok_or_else(|| invalid("life cost overflow"))?;
        let payer = self.player(seat_name(controller)?)?;
        if amount > 0 && payer.defense_protected {
            return Err(EngineFailure::IllegalPlay(
                "leader cannot lose defense".into(),
            ));
        }
        let life = payer
            .leader
            .get("life")
            .and_then(serde_json::Value::as_i64)
            .ok_or_else(|| invalid("invalid leader life"))?;
        if life < amount {
            return Err(EngineFailure::IllegalPlay(
                "insufficient leader life".into(),
            ));
        }
        Ok(amount)
    }

    pub(super) fn internal_pay_life(
        &mut self,
        execution: &mut Execution,
        instruction: &Instruction,
        delta: i64,
    ) -> Result<Quantity> {
        let amount = self.internal_check_life_payment(execution.context.controller, delta)?;
        self.internal_life(execution, instruction)?;
        Ok(Quantity {
            amount: Int(amount),
            unit: QuantityUnit::Life,
        })
    }

    pub(super) fn internal_life(
        &mut self,
        execution: &mut Execution,
        instruction: &Instruction,
    ) -> Result<()> {
        let Action::Life { player, change } = &instruction.action else {
            return Err(unsupported("life action"));
        };
        let player = execution.player(self, player)?;
        let seat = seat_name(player)?;
        let before = self
            .player(seat)?
            .leader
            .get("life")
            .and_then(serde_json::Value::as_i64)
            .ok_or_else(|| invalid("invalid leader life"))?;
        let after = match change {
            NumericChange::Add { amount } => before
                .checked_add(execution.integer(self, amount)?.0)
                .ok_or_else(|| invalid("leader life overflow"))?,
            NumericChange::Set { amount } => execution.integer(self, amount)?.0,
            NumericChange::SetOriginal {} => {
                return Err(unsupported("leader life has no printed stat"));
            }
        };
        let after = if after < before && self.player(seat)?.defense_protected {
            before
        } else {
            after
        };
        let delta = after
            .checked_sub(before)
            .ok_or_else(|| invalid("leader life delta overflow"))?;
        let outcome = LifeChangeEvent {
            subject: player,
            before: Int(before),
            after: Int(after),
            delta: Int(delta),
        };
        let life_before = SnapshotId(self.state.ir_epoch);
        if delta != 0 {
            self.change_life(seat, after)?;
            self.life_change_triggers(
                &[(seat.to_owned(), before, after)],
                &execution.frame().cause,
                false,
                life_before,
            )?;
            execution.record_fact(self, Fact::LifeChange(outcome));
        }
        execution
            .receipts
            .insert(instruction.receipt, InstructionOutcome::Life(outcome));
        Ok(())
    }
}

pub(super) const fn is_cost(action: &Action) -> bool {
    matches!(action, Action::Life { player: PlayerRef::Controller {}, change: NumericChange::Add { amount: Expr::Literal(Int(delta)) } } if *delta <= 0)
}
