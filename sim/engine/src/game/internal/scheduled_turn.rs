//! Typed insertion uses the same queue and next-turn selection as rule turns.

use super::{Execution, Game, InstructionOutcome, Result, invalid, seat_name, unsupported};
use crate::game::Seat;
use crate::ir::{Action, Instruction, PlayerRef, ScheduleAnchor, ScheduleToken, TurnOperation};

pub(super) fn check_action(action: &Action) -> Result<()> {
    if matches!(action, Action::ScheduleTurn { .. })
        && !matches!(
            action,
            Action::ScheduleTurn {
                player: PlayerRef::Controller {},
                operation: TurnOperation::InsertBefore {
                    anchor: ScheduleAnchor::NextTurn {}
                } | TurnOperation::SkipNext {},
                ..
            }
        )
    {
        return Err(unsupported("controller turn scheduling"));
    }
    Ok(())
}

impl Game {
    pub(super) fn internal_schedule_turn(
        &mut self,
        execution: &mut Execution,
        instruction: &Instruction,
    ) -> Result<()> {
        check_action(&instruction.action)?;
        let player = execution.player(self, &PlayerRef::Controller {})?;
        let seat =
            Seat::parse(seat_name(player)?).ok_or_else(|| invalid("invalid scheduled seat"))?;
        if matches!(
            instruction.action,
            Action::ScheduleTurn {
                operation: TurnOperation::SkipNext {},
                ..
            }
        ) {
            self.skip_next_turn(seat)?;
        } else {
            self.insert_extra_turns(seat, 1)?;
        }
        execution.receipts.insert(
            instruction.receipt,
            InstructionOutcome::ScheduledTurn(ScheduleToken(self.state.ir_epoch.value())),
        );
        Ok(())
    }
}
