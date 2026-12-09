//! Termination commits the executed prefix and releases every continuation without rollback.

use super::{ExecutionId, Game, PlayerId, Progress, Result, invalid, seat_name};
use crate::game::rule_event::{EventCause, RuleEvent};
use crate::game::turn_state::{EndingRule, GameOutcome};
use crate::game::{Seat, Step};
use core::mem::take;

/// Successful rules termination; an interrupted execution has no resolved fact.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Terminal {
    /// Execution interrupted by termination, if a body or play question was active.
    pub execution: Option<ExecutionId>,
    /// Already performed instruction receipts and facts, with complete=false.
    pub progress: Option<Progress>,
    /// Committed events through the terminal rule result.
    pub step: Step,
}

impl Game {
    pub(in crate::game::internal) fn internal_effect_terminal(
        &mut self,
        execution: ExecutionId,
        mut progress: Progress,
    ) -> Terminal {
        progress.complete = false;
        Terminal {
            execution: Some(execution),
            progress: Some(progress),
            step: Step {
                outcome: "game-end".into(),
                events: take(&mut self.emitted),
            },
        }
    }

    pub(in crate::game) fn internal_terminal_cleanup(&mut self) {
        self.typed = None;
        self.prepared.clear();
        self.card_runtime.terminate();
    }

    /// Surrender immediately, including while a play or pending-order question is waiting.
    ///
    /// # Errors
    /// Rejects an invalid player or an already ended game without changing authority.
    pub fn concede_internal(&mut self, actor: PlayerId) -> Result<Terminal> {
        let seat = seat_name(actor)?;
        if self.state.game.is_some() {
            return Err(invalid("game already ended"));
        }
        let epoch = self
            .state
            .ir_epoch
            .value()
            .checked_add(1)
            .ok_or_else(|| invalid("IR epoch exhausted"))?;
        let interrupted = self.typed.take();
        let interrupted_id = interrupted.as_ref().map(|execution| execution.id);
        let progress = interrupted.map(|execution| {
            let mut progress = execution.progress();
            progress.complete = false;
            progress
        });
        self.internal_terminal_cleanup();
        self.set_ir_epoch(epoch);
        self.state.game = Some(GameOutcome {
            winner: Seat::parse(seat).map(Seat::opponent),
            rule: EndingRule::Concession,
        });
        let group = self.group();
        self.emit(
            &RuleEvent::Result {
                player: seat,
                won: false,
                ability: None,
            },
            &EventCause::rule("1.2.3"),
            group,
        );
        Ok(Terminal {
            execution: interrupted_id,
            progress,
            step: Step {
                outcome: "game-end".into(),
                events: take(&mut self.emitted),
            },
        })
    }
}
