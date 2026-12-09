use super::{
    Execution, Game, InputDomain, PlayState, Result, Slot, Wait, invalid, seat_name, unsupported,
};
use crate::game::player::IntegerSource;
use crate::ir::x_pp;
use crate::ir::{
    Action, Binding, Cardinality, CostSpec, Expr, Int, Nat, PlayerRef, Resource, ResourceOperation,
};

#[derive(Default)]
pub(super) struct Budget {
    pub(super) fixed: i64,
    pub(super) copies: u64,
}
impl Budget {
    pub(super) fn include(
        &mut self,
        costs: &CostSpec,
        binding: Option<Binding<Nat>>,
        read_pp: impl Fn(Int) -> Result<Int>,
    ) -> Result<()> {
        self.include_resolved(costs, binding, read_pp, |_| None)
    }

    pub(super) fn include_resolved(
        &mut self,
        costs: &CostSpec,
        binding: Option<Binding<Nat>>,
        read_pp: impl Fn(Int) -> Result<Int>,
        resolved: impl Fn(Binding<Nat>) -> Option<Nat>,
    ) -> Result<()> {
        let CostSpec::Ordered { steps } = costs else {
            return Err(unsupported("X cost alternatives"));
        };
        for step in steps {
            let Action::Resource {
                player: PlayerRef::Controller {},
                resource: Resource::PpCurrent,
                operation: ResourceOperation::Pay,
                amount,
            } = &step.instruction.action
            else {
                continue;
            };
            if let Expr::Literal(value) = amount {
                let Int(value) = read_pp(*value)?;
                self.fixed = self
                    .fixed
                    .checked_add(value)
                    .ok_or_else(|| invalid("X fixed PP overflow"))?;
            } else if binding.is_some() && x_pp::amount(amount) == binding {
                self.copies = self
                    .copies
                    .checked_add(1)
                    .ok_or_else(|| invalid("X PP copies overflow"))?;
            } else if let Some(chosen) = x_pp::amount(amount).and_then(&resolved) {
                let Int(value) = read_pp(Int(i64::try_from(chosen.0).map_err(invalid)?))?;
                self.fixed = self
                    .fixed
                    .checked_add(value)
                    .ok_or_else(|| invalid("X fixed PP overflow"))?;
            } else {
                return Err(unsupported("X PP amount"));
            }
        }
        Ok(())
    }
}

impl Game {
    pub(super) fn internal_x_parameter(
        &mut self,
        execution: &mut Execution,
        play: &mut PlayState,
    ) -> Result<bool> {
        let Some(declaration) = play.parameters.front() else {
            return Ok(false);
        };
        let Some(binding) = x_pp::parameter(declaration) else {
            return Ok(false);
        };
        let maximum = self.affordable_x_maximum(execution, play, binding)?;
        let decision = play
            .parameters
            .pop_front()
            .ok_or_else(|| invalid("missing X parameter"))?;
        let Some(maximum) = maximum else {
            execution.slots.insert(binding.key(), Slot::Natural(Nat(0)));
            return Ok(false);
        };
        let bounds = Cardinality {
            minimum: Nat(0),
            maximum: Some(maximum),
        };
        self.internal_wait(
            execution,
            decision.id,
            execution.context.controller,
            InputDomain::Integer(bounds),
            Wait::Integer {
                binding: super::super::super::declaration::NumberBinding::Natural(binding),
                bounds,
                source: IntegerSource::XCost,
                purpose: super::super::super::player::purpose(&decision.kind),
                declaration: None,
            },
        )?;
        Ok(true)
    }

    fn affordable_x_maximum(
        &self,
        execution: &Execution,
        play: &PlayState,
        binding: Binding<Nat>,
    ) -> Result<Option<Nat>> {
        if play.exchange.is_some() || play.resource_entry.is_some() {
            return Err(unsupported("X beside card cost exchange"));
        }
        let mut budget = Budget::default();
        let resolved = |parameter: Binding<Nat>| match execution.slots.get(&parameter.key()) {
            Some(Slot::Natural(value)) => Some(*value),
            None if play
                .parameters
                .iter()
                .any(|decision| x_pp::parameter(decision) == Some(parameter)) =>
            {
                Some(Nat(0))
            }
            _ => None,
        };
        budget.include_resolved(
            &play.costs,
            Some(binding),
            |printed| self.internal_card_pp_amount(execution, execution.spell, printed),
            resolved,
        )?;
        budget.include_resolved(&play.mode_costs, Some(binding), Ok, resolved)?;
        let mut costs = vec![&*play.costs, &*play.mode_costs];
        if let Some((_, additional)) = play.additional.as_deref() {
            budget.include_resolved(&additional.play.costs, Some(binding), Ok, resolved)?;
            costs.push(&additional.play.costs);
        }
        for payment in &play.optional {
            if payment.accepted == Some(true) {
                budget.include_resolved(&payment.costs, Some(binding), Ok, resolved)?;
                costs.push(&payment.costs);
            }
        }
        let counter_maximum = super::counter_budget::maximum(self, execution, binding, &costs)?;
        let hand_maximum = self.discard_x_maximum(execution, binding, &costs)?;
        if budget.copies == 0 && counter_maximum.is_none() && hand_maximum.is_none() {
            return Ok(None);
        }
        let current = self
            .player(seat_name(execution.context.controller)?)?
            .pp
            .current()
            .unwrap_or_default();
        let available = current
            .checked_sub(budget.fixed)
            .ok_or_else(|| invalid("X PP budget overflow"))?;
        if available < 0 {
            return Err(crate::EngineFailure::IllegalPlay(
                "insufficient fixed PP before X".into(),
            ));
        }
        let available = u64::try_from(available).map_err(invalid)?;
        let pp_maximum = if budget.copies == 0 {
            None
        } else {
            Some(
                available
                    .checked_div(budget.copies)
                    .ok_or_else(|| invalid("X PP copies"))?,
            )
        };
        Ok([pp_maximum, counter_maximum, hand_maximum]
            .into_iter()
            .flatten()
            .min()
            .map(Nat))
    }

    fn discard_x_maximum(
        &self,
        execution: &Execution,
        binding: Binding<Nat>,
        costs: &[&CostSpec],
    ) -> Result<Option<u64>> {
        let mut variable = 0_usize;
        let mut others = false;
        for cost in costs {
            let CostSpec::Ordered { steps } = cost else {
                return Err(unsupported("X hand cost alternatives"));
            };
            for step in steps {
                if x_pp::discard_amount(&step.instruction.action) == Some(binding) {
                    variable = variable.saturating_add(1);
                    continue;
                }
                others |= matches!(step.instruction.action, Action::Discard { .. });
            }
        }
        match (variable, others) {
            (0, _) => Ok(None),
            (1, false) => {
                let seat = seat_name(execution.context.controller)?;
                Ok(Some(
                    u64::try_from(self.zone_count(seat, "hand")).map_err(invalid)?,
                ))
            }
            _ => Err(unsupported(
                "X must be the only hand cost for this declaration",
            )),
        }
    }
}
