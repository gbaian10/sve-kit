//! Body resource increases record actual changes independently of payment completion.

use super::{
    Execution, Game, InstructionOutcome, Result, invalid, number_plan::AmountPlan, seat_name,
    unsupported,
};
use crate::EngineFailure;
use crate::game::rule_event::{NumberChange, ResourceChange, RuleEvent};
use crate::ir::{
    Action, Expr, Instruction, Int, PlayerId, PlayerRef, Quantity, QuantityUnit, Resource,
    ResourceOperation,
};

/// Authority-only result of one body resource instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResourceOutcome {
    /// Player whose resource changed.
    pub player: PlayerId,
    /// Explicitly requested resource.
    pub resource: Resource,
    /// Requested nonnegative increase, distinct from the actual delta.
    pub requested: Int,
    /// Value before the increase.
    pub before: Int,
    /// Value after checked arithmetic and any PP cap apply.
    pub after: Int,
    /// Actual increase, including zero when a PP resource is already full.
    pub actual: Int,
}

pub(super) fn check_action(action: &Action) -> Result<()> {
    let Action::Resource {
        player: PlayerRef::Controller {},
        resource: Resource::PpCurrent | Resource::PpMaximum | Resource::Ep,
        operation: ResourceOperation::Add,
        amount,
    } = action
    else {
        return if matches!(action, Action::Resource { .. }) {
            Err(unsupported("nonnegative own resource increase"))
        } else {
            Ok(())
        };
    };
    if !AmountPlan::compile(amount)?.proven_nonnegative() {
        return Err(unsupported(
            "resource increase cannot be proved nonnegative",
        ));
    }
    Ok(())
}

pub(super) const fn maximum_pp_cost(action: &Action) -> bool {
    matches!(action, Action::Resource {
        player: PlayerRef::Controller {},
        resource: Resource::PpMaximum,
        operation: ResourceOperation::Pay,
        amount: Expr::Literal(amount),
    } if amount.0 > 0)
}

impl Game {
    pub(super) fn internal_pay_maximum_pp(
        &mut self,
        execution: &Execution,
        amount: Int,
    ) -> Result<Quantity> {
        let seat = seat_name(execution.context.controller)?;
        let pp = &mut self.player_mut(seat)?.pp;
        let before = pp.maximum().ok_or_else(|| invalid("invalid PP value"))?;
        let current = pp.current().ok_or_else(|| invalid("invalid PP value"))?;
        if before < amount.0 {
            return Err(EngineFailure::IllegalPlay("insufficient maximum PP".into()));
        }
        let after = before
            .checked_sub(amount.0)
            .ok_or_else(|| invalid("maximum PP payment overflow"))?;
        let delta = amount
            .0
            .checked_neg()
            .ok_or_else(|| invalid("maximum PP payment overflow"))?;
        pp.set_maximum(after);
        pp.set_current(current.min(after));
        let frame = execution.frame();
        let group = self.group();
        self.emit(
            &RuleEvent::Resource {
                player: seat,
                kind: ResourceChange::MaximumPp {
                    source: &frame.source,
                },
                change: NumberChange {
                    before,
                    after,
                    amount: delta,
                },
            },
            &frame.cause,
            group,
        );
        Ok(Quantity {
            amount,
            unit: QuantityUnit::Pp,
        })
    }

    pub(super) fn internal_resource(
        &mut self,
        execution: &mut Execution,
        instruction: &Instruction,
    ) -> Result<()> {
        check_action(&instruction.action)?;
        let Action::Resource {
            resource, amount, ..
        } = &instruction.action
        else {
            return Err(unsupported("resource recovery amount"));
        };
        let resource = *resource;
        let requested = execution.integer(self, amount)?;
        if requested.0 < 0 {
            return Err(EngineFailure::Invariant(
                "proved resource increase became negative".into(),
            ));
        }
        if resource == Resource::Ep {
            return self.internal_ep_increase(execution, instruction, requested);
        }
        let player = execution.context.controller;
        let seat = seat_name(player)?;
        let pp = &self.player(seat)?.pp;
        let current = pp.current().ok_or_else(|| invalid("invalid PP value"))?;
        let maximum = pp.maximum().ok_or_else(|| invalid("invalid PP value"))?;
        if !(0..=10).contains(&maximum) || !(0..=maximum).contains(&current) {
            return Err(invalid("invalid PP bounds"));
        }
        let (before, cap) = if resource == Resource::PpMaximum {
            (maximum, 10)
        } else {
            (current, maximum)
        };
        let actual = requested.0.min(cap.saturating_sub(before));
        let after = before
            .checked_add(actual)
            .ok_or_else(|| invalid("PP recovery overflow"))?;
        let updated_pp = &mut self.player_mut(seat)?.pp;
        if resource == Resource::PpMaximum {
            updated_pp.set_maximum(after);
        } else {
            updated_pp.set_current(after);
        }
        if actual > 0 {
            let group = self.group();
            let frame = execution.frame();
            let kind = if resource == Resource::PpCurrent {
                ResourceChange::Pp
            } else {
                ResourceChange::MaximumPp {
                    source: &frame.source,
                }
            };
            self.emit(
                &RuleEvent::Resource {
                    player: seat,
                    kind,
                    change: NumberChange {
                        before,
                        after,
                        amount: actual,
                    },
                },
                &frame.cause,
                group,
            );
        }
        execution.receipts.insert(
            instruction.receipt,
            InstructionOutcome::Resource(ResourceOutcome {
                player,
                resource,
                requested,
                before: Int(before),
                after: Int(after),
                actual: Int(actual),
            }),
        );
        Ok(())
    }

    fn internal_ep_increase(
        &mut self,
        execution: &mut Execution,
        instruction: &Instruction,
        requested: Int,
    ) -> Result<()> {
        let player = execution.context.controller;
        let seat = seat_name(player)?;
        let before = self.player(seat)?.ep;
        if before < 0 {
            return Err(invalid("negative EP value"));
        }
        let after = before.checked_add(requested.0).ok_or_else(|| {
            EngineFailure::Invariant("EP increase exceeds the integer representation".into())
        })?;
        self.player_mut(seat)?.set_ep(after);
        if requested.0 > 0 {
            let group = self.group();
            self.emit(
                &RuleEvent::Resource {
                    player: seat,
                    kind: ResourceChange::Ep {
                        source: &execution.frame().source,
                    },
                    change: NumberChange {
                        before,
                        after,
                        amount: requested.0,
                    },
                },
                &execution.frame().cause,
                group,
            );
        }
        execution.receipts.insert(
            instruction.receipt,
            InstructionOutcome::Resource(ResourceOutcome {
                player,
                resource: Resource::Ep,
                requested,
                before: Int(before),
                after: Int(after),
                actual: requested,
            }),
        );
        Ok(())
    }
}
