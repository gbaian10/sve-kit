use super::duration::EffectEnd;
use super::number_plan::CostAmountPlan;
use super::{Execution, Game, InstructionOutcome, Result, invalid, unsupported};
use crate::catalog::{PrintedCost, PrintingSlot};
use crate::game::object_state::ObjectNumber;
use crate::game::object_table::ObjectSlot;
use crate::game::player::Viewer;
use crate::game::player::observation::InstalledEffect;
use crate::game::{Frame, ObjectTable};
use crate::ir::number_bounds;
use crate::ir::{
    Action, CostChange, CostKind, DurationEnd, Effect, EffectId, Expr, InstallationSubjects,
    InstallationTime, Instruction, Int, Selector, TimeAnchor,
};
use alloc::collections::BTreeSet;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(in crate::game) struct CostState {
    generation: u64,
    effects: Vec<CostModifier>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct CostModifier {
    origin_record: super::observation::EffectOrigin,
    effect: u64,
    execution: u64,
    timestamp: u64,
    evolution: bool,
    change: Change,
    end: EffectEnd,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
enum Change {
    Delta(i64),
    Set(i64),
    LiveDelta(u64),
}

#[derive(Clone, Debug)]
pub(in crate::game::internal) struct LiveCost {
    plan: CostAmountPlan,
    execution: Execution,
}

fn live_delta(change: &CostChange) -> bool {
    matches!(change, CostChange::Delta { amount }
        if number_bounds::integer(amount).upper <= 0 && CostAmountPlan::compile(amount).is_ok())
}

fn fixed_change(change: &CostChange) -> Result<Change> {
    match change {
        CostChange::Delta {
            amount: Expr::Literal(Int(amount)),
        } => Ok(Change::Delta(*amount)),
        CostChange::Set {
            amount: Expr::Literal(Int(amount)),
        } if *amount >= 0 => Ok(Change::Set(*amount)),
        _ => Err(unsupported("installed fixed cost change")),
    }
}

pub(super) fn check_action(action: &Action) -> Result<()> {
    if let Action::InstallEffect {
        subjects,
        capture,
        effect,
        duration,
    } = action
        && let Effect::CostModifier {
            kind,
            subjects: selected,
            change,
            duration: inner,
            usage,
        } = effect.as_ref()
    {
        if matches!(subjects, InstallationSubjects::Players { .. }) {
            return super::card::other_costs::check_install(action);
        }
        let InstallationSubjects::Objects { objects, affected } = subjects else {
            return Err(unsupported("cost modifier subjects"));
        };
        let supported = match kind {
            CostKind::Play => {
                matches!(objects, Selector::MoveAfter { .. } | Selector::Bound { .. })
                    && (live_delta(change)
                        || matches!(change, CostChange::Set { amount: Expr::Literal(Int(amount)) } if *amount >= 0))
                    && matches!(
                        duration.end,
                        DurationEnd::CurrentTurnEnd {} | DurationEnd::NoTemporalExpiry {}
                    )
            }
            CostKind::Evolution => {
                (matches!(objects, Selector::Objects { .. } | Selector::Bound { .. })
                    || super::card::selection::public_zone_selector(objects).is_ok())
                    && (matches!(
                        change,
                        CostChange::Delta {
                            amount: Expr::Literal(_)
                        }
                    ) || matches!(change, CostChange::Set { amount: Expr::Literal(Int(amount)) } if *amount >= 0))
                    && matches!(
                        duration.end,
                        DurationEnd::CurrentTurnEnd {} | DurationEnd::NoTemporalExpiry {}
                    )
            }
            CostKind::QuickActivation => false,
        };
        if !supported
            || *capture != InstallationTime::InstructionStart
            || selected
                != &(Selector::Bound {
                    reference: *affected,
                })
            || inner != duration
            || usage.is_some()
            || duration.usage.is_some()
            || !duration.intervals.is_empty()
            || duration.anchor != (TimeAnchor::Installation {})
        {
            return Err(unsupported("cost modifier shape or duration"));
        }
    }
    Ok(())
}

pub(super) fn printed_cost(value: &Value) -> Result<i64> {
    PrintedCost::read(value).amount()
}

pub(super) fn printed_play_cost(value: &Value) -> Result<i64> {
    PrintedCost::read(value).play_amount()
}

impl Game {
    fn resolved_cost_change(&self, change: Change) -> Result<Change> {
        if let Change::LiveDelta(id) = change {
            let formula = self
                .card_runtime
                .live_costs
                .get(&id)
                .ok_or_else(|| invalid("missing live cost formula"))?;
            Ok(Change::Delta(
                formula.plan.evaluate(&formula.execution, self)?,
            ))
        } else {
            Ok(change)
        }
    }

    pub(in crate::game) fn internal_cost_active(&self) -> bool {
        self.internal_granted_cost_active(None)
            || self
                .state
                .ir_cost
                .keys()
                .any(|id| self.internal_cost_layered(id))
    }

    pub(in crate::game) fn internal_cost_layered(&self, id: &str) -> bool {
        self.internal_granted_cost_active(Some(id))
            || self.state.ir_cost.get(id).is_some_and(|state| {
                state.effects.iter().any(|effect| !effect.evolution)
                    && self
                        .state
                        .objects
                        .get(id)
                        .is_some_and(|object| object.generation == state.generation)
            })
    }

    pub(in crate::game) fn internal_effective_cost(&self, id: &str) -> Result<i64> {
        let object = self.object(id)?;
        if object.state.evolved_with().is_none() && object.state.signed_face_or_front() != 0 {
            return Err(unsupported("evolved cost information"));
        }
        if object.state.has_number(ObjectNumber::Cost) {
            object
                .state
                .number(ObjectNumber::Cost)
                .ok_or_else(|| invalid("invalid effective cost"))
        } else {
            self.internal_printed_cost(id)?.amount()
        }
        .map(|cost| cost.max(0))
    }

    pub(super) fn internal_cost_print(&self, id: &str) -> Result<&Value> {
        let (card, face) = self.internal_cost_coordinate(id)?;
        self.catalog.face(card, face)
    }

    pub(super) fn internal_printed_cost(&self, id: &str) -> Result<&PrintedCost> {
        let (card, face, slot) = self.cost_face(id)?;
        Ok(&self.catalog.printed_face(slot, card, face)?.cost)
    }

    pub(super) fn internal_cost_coordinate(&self, id: &str) -> Result<(&str, usize)> {
        let (card, face, _) = self.cost_face(id)?;
        Ok((card, face))
    }

    fn cost_face(&self, id: &str) -> Result<(&str, usize, Option<PrintingSlot>)> {
        let object = self.object(id)?;
        if let Some(copied) = &object.copied_characteristics {
            return Ok((
                &copied.cost.card,
                copied.cost.face,
                self.catalog.printing_slot(&copied.cost.card),
            ));
        }
        if object.state.evolved_with().is_some() {
            self.effective_print(object)?;
            Ok((&object.card, 0, self.object_printing_slot(object)))
        } else {
            self.information_face(object)
        }
    }

    // `intrinsic_play_unaffordable` must rule out every play-cost input read here.
    pub(in crate::game::internal) fn internal_installed_play_parts(
        &self,
        id: &str,
        mut base: i64,
        mut delta: i64,
    ) -> Result<(i64, i64)> {
        delta = delta
            .checked_add(self.internal_granted_play_delta(id)?)
            .ok_or_else(|| invalid("granted play cost overflow"))?;
        let generation = self.object(id)?.generation;
        if let Some(state) = self
            .state
            .ir_cost
            .get(id)
            .filter(|state| state.generation == generation)
        {
            for effect in state.effects.iter().filter(|effect| !effect.evolution) {
                match self.resolved_cost_change(effect.change)? {
                    Change::Set(amount) => base = amount,
                    Change::LiveDelta(_) => return Err(invalid("unresolved live cost")),
                    Change::Delta(amount) => {
                        delta = delta
                            .checked_add(amount)
                            .ok_or_else(|| invalid("play cost overflow"))?;
                    }
                }
            }
        }
        Ok((base, delta))
    }

    pub(in crate::game) fn internal_installed_evolution_cost(
        &self,
        id: &str,
        base: i64,
    ) -> Result<i64> {
        let extra = CostChange::Delta {
            amount: Expr::Literal(Int(self.internal_static_evolution_delta(id)?)),
        };
        self.installed_cost_with(id, base, CostKind::Evolution, Some(&extra))
    }

    fn installed_cost_with(
        &self,
        id: &str,
        mut base: i64,
        kind: CostKind,
        extra: Option<&CostChange>,
    ) -> Result<i64> {
        let generation = self.object(id)?.generation;
        let changes = self
            .state
            .ir_cost
            .get(id)
            .filter(|state| state.generation == generation)
            .into_iter()
            .flat_map(|state| state.effects.iter())
            .filter(|effect| effect.evolution == (kind == CostKind::Evolution))
            .map(|effect| effect.change)
            .chain(extra.map(fixed_change).transpose()?);
        let mut delta = if kind == CostKind::Play {
            self.internal_granted_play_delta(id)?
        } else {
            0
        };
        for change in changes {
            match self.resolved_cost_change(change)? {
                Change::Delta(amount) => {
                    delta = delta
                        .checked_add(amount)
                        .ok_or_else(|| invalid("cost overflow"))?;
                }
                Change::Set(amount) => base = amount,
                Change::LiveDelta(_) => return Err(invalid("unresolved live cost")),
            }
        }
        base.checked_add(delta)
            .ok_or_else(|| invalid("cost overflow"))
    }

    fn prepare_cost_change(
        &self,
        execution: &Execution,
        change: &CostChange,
    ) -> Result<(Option<LiveCost>, CostChange)> {
        let live = match change {
            CostChange::Delta { amount } if !matches!(amount, Expr::Literal(_)) => Some(LiveCost {
                plan: CostAmountPlan::compile(amount)?,
                execution: execution.clone(),
            }),
            _ => None,
        };
        let quoted = if let Some(formula) = &live {
            CostChange::Delta {
                amount: Expr::Literal(Int(formula.plan.evaluate(&formula.execution, self)?)),
            }
        } else {
            change.clone()
        };
        Ok((live, quoted))
    }

    pub(super) fn internal_install_cost(
        &mut self,
        execution: &mut Execution,
        instruction: &Instruction,
    ) -> Result<()> {
        if matches!(
            &instruction.action,
            Action::InstallEffect {
                subjects: InstallationSubjects::Players { .. },
                ..
            }
        ) {
            return self.internal_install_player_cost(execution, instruction);
        }
        let Action::InstallEffect {
            subjects: InstallationSubjects::Objects { objects, .. },
            effect,
            duration,
            ..
        } = &instruction.action
        else {
            return Err(unsupported("cost installation"));
        };
        let Effect::CostModifier { kind, change, .. } = effect.as_ref() else {
            return Err(unsupported("cost change"));
        };
        let end = EffectEnd::at(self, execution, &duration.end)?;
        let (live, quoted) = self.prepare_cost_change(execution, change)?;
        let mut subjects = Vec::new();
        for reference in execution.objects(self, objects)? {
            let id = execution.object_id(reference)?;
            let object = self.object(id)?;
            if object.generation != reference.generation.0 {
                continue;
            }
            if object.zone
                != if *kind == CostKind::Play {
                    "ex"
                } else {
                    "field"
                }
            {
                return Err(unsupported("cost modifier target zone"));
            }
            self.installed_cost_with(id, 0, *kind, Some(&quoted))?;
            subjects.push((id.to_owned(), reference));
        }
        let installed = EffectId(self.state.next_ir_effect);
        if !subjects.is_empty() {
            self.state.next_ir_effect = self
                .state
                .next_ir_effect
                .checked_add(1)
                .ok_or_else(|| invalid("cost effect identities exhausted"))?;
        }
        let stored_change = if let Some(formula) = live {
            if !subjects.is_empty() {
                self.card_runtime.live_costs.insert(installed.0, formula);
            }
            Change::LiveDelta(installed.0)
        } else {
            fixed_change(change)?
        };
        let origin_record =
            super::observation::EffectOrigin::capture(self, execution, &instruction.source)?;
        for (id, reference) in &subjects {
            let state = self
                .state
                .ir_cost
                .entry(id.clone())
                .or_insert_with(|| CostState {
                    generation: reference.generation.0,
                    effects: Vec::new(),
                });
            if state.generation != reference.generation.0 {
                *state = CostState {
                    generation: reference.generation.0,
                    effects: Vec::new(),
                };
            }
            state.effects.push(CostModifier {
                origin_record: origin_record.clone(),
                effect: installed.0,
                execution: execution.id.0,
                timestamp: execution.timestamp,
                evolution: *kind == CostKind::Evolution,
                change: stored_change,
                end,
            });
        }
        execution.receipts.insert(
            instruction.receipt,
            InstructionOutcome::Installed(
                subjects
                    .into_iter()
                    .map(|(_, reference)| reference)
                    .collect(),
            ),
        );
        Ok(())
    }

    pub(super) fn internal_play_move(
        &mut self,
        holder: &str,
        destination: &str,
        frame: &Frame,
    ) -> Result<()> {
        let object = self.object(holder)?;
        if !matches!(
            (object.zone.as_str(), destination),
            ("hand" | "ex" | "cemetery" | "banish", "resolution") | ("resolution", "field")
        ) {
            return Err(unsupported("card play rule movement"));
        }
        self.internal_rule_carry_ready(holder)?;
        self.move_playing_card(holder, destination, frame)
    }

    pub(in crate::game) fn internal_rule_carry_ready(&self, holder: &str) -> Result<()> {
        let object = self.object(holder)?;
        object
            .generation
            .checked_add(1)
            .ok_or_else(|| invalid("rule movement generation exhausted"))?;
        if let Some(counters) = object.state.counters() {
            // The callers carry EX and Resolution objects only into Resolution or Field,
            // where moved_attributes retains their state (CR 10.6.2.1.3 and 10.6.2.8.1.1).
            let carries_counters = matches!(object.zone.as_str(), "ex" | "resolution");
            for count in counters.values() {
                let count = count
                    .as_i64()
                    .filter(|count| *count >= 0)
                    .ok_or_else(|| invalid("invalid counter for rule movement"))?;
                if count != 0 && !carries_counters {
                    return Err(unsupported("unimplemented counter rule carry"));
                }
            }
        }
        Ok(())
    }

    // Every supported per-object effect crosses rule movements at this shared commit boundary.
    pub(in crate::game) fn internal_commit_rule_carry(
        &mut self,
        holder: &str,
        before: u64,
    ) -> Result<()> {
        let generation = self.object(holder)?.generation;
        if let Some(state) = self
            .state
            .ir_cost
            .get_mut(holder)
            .filter(|state| state.generation == before)
        {
            state.generation = generation;
        }
        self.internal_numeric_rule_carry(holder, before, generation);
        self.internal_ability_restrictions_rule_carry(holder, before, generation);
        self.internal_grants_rule_carry(holder, before)
    }

    fn retain_live_costs(&mut self) {
        let retained = self
            .state
            .ir_cost
            .values()
            .flat_map(|state| &state.effects)
            .filter_map(|effect| {
                if let Change::LiveDelta(id) = effect.change {
                    Some(id)
                } else {
                    None
                }
            })
            .collect::<BTreeSet<_>>();
        if self
            .card_runtime
            .live_costs
            .keys()
            .any(|id| !retained.contains(id))
        {
            self.card_runtime
                .live_costs
                .retain(|id, _| retained.contains(id));
        }
    }

    pub(super) fn internal_cost_cleanup(&mut self) {
        let current = |objects: &ObjectTable, id: &str, cost: &CostState| {
            objects
                .get(id)
                .is_some_and(|object| object.generation == cost.generation)
        };
        if self
            .state
            .ir_cost
            .iter()
            .any(|(id, cost)| !current(&self.state.objects, id, cost))
        {
            let state = &mut *self.state;
            state
                .ir_cost
                .retain(|id, cost| current(&state.objects, id, cost));
        }
        self.retain_live_costs();
    }

    pub(super) fn internal_cost_end_turn(&mut self, turn: u64) {
        self.internal_player_cost_end_turn(turn);
        self.internal_cost_cleanup();
        self.state.ir_cost.retain(|_, state| {
            state
                .effects
                .retain(|effect| effect.end != EffectEnd::Turn(turn));
            !state.effects.is_empty()
        });
        self.retain_live_costs();
    }
}

impl Game {
    /// Drop the boards installed cost formulas still hold from the plays that installed them: a
    /// formula reads the current board alone. `false` when one of them cannot be dropped.
    pub(in crate::game) fn release_cost_origins(&mut self) -> bool {
        // A formula whose last holder was dealt again no longer contributes to this game.
        self.retain_live_costs();
        for formula in self.card_runtime.live_costs.values_mut() {
            if formula.execution.nested.is_some() {
                return false;
            }
            formula.execution.origin = None;
            if let Some(play) = formula.execution.play.as_mut() {
                play.forget_snapshot();
            }
        }
        true
    }

    pub(super) fn observed_cost_effects(
        &self,
        perspective: Viewer,
        slot: ObjectSlot,
    ) -> Result<Vec<InstalledEffect>> {
        use crate::game::player::observation::{InstalledChange, NumberChange};
        let holder = self.slot_id(slot)?;
        let object = self.object(slot)?;
        self.state
            .ir_cost
            .get(holder)
            .filter(|state| state.generation == object.generation)
            .into_iter()
            .flat_map(|state| &state.effects)
            .map(|effect| {
                Ok(InstalledEffect {
                    source: effect.origin_record.observed(self, perspective),
                    expires: effect.end.observed()?,
                    main_live: true,
                    intervals: vec![],
                    active: true,
                    change: InstalledChange::Cost {
                        kind: if effect.evolution {
                            CostKind::Evolution
                        } else {
                            CostKind::Play
                        },
                        change: match self.resolved_cost_change(effect.change)? {
                            Change::Delta(amount) => NumberChange::Add(amount),
                            Change::Set(amount) => NumberChange::Set(amount),
                            Change::LiveDelta(_) => return Err(invalid("unresolved live cost")),
                        },
                    },
                })
            })
            .collect()
    }
}
