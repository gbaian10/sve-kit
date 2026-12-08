//! Frozen numeric layers ordered by authority proper-play facts.

pub(super) mod pilot;
#[cfg(test)]
mod tests;

use crate::game::object_state::{Flag, ObjectNumber};
use crate::game::object_table::Locate;
use crate::game::player::Viewer;
use crate::game::player::observation::InstalledEffect;
use crate::game::{ObjectState, ObjectTable};

use super::duration::{EffectEnd, TurnInterval};
use super::number_plan::AmountPlan;
use super::observation::EffectOrigin;
use super::{Execution, Fact, Game, InstructionOutcome, Result, invalid, unsupported};
use crate::ir::dice as ir_dice;
use crate::ir::{
    Action, Bool, CharacteristicPatch, CommitId, ContinuousLayer, Control, Duration, DurationEnd,
    Effect, EffectId, EffectReference, EffectTarget, EventPayload, ExecutionId, ExecutionRef, Expr,
    InstallationSubjects, Instruction, Int, Interval, Node, NonEmpty, NumericChange, ObjectOperand,
    ObjectRef, Program, RuntimeHolder, Selector, SnapshotId, Stat, StatChangeEvent,
    StatChangeReason, StatDelta, StatOperation, TimeAnchor, TimestampBasis, ZoneKind,
};
use alloc::sync::Arc;
use core::iter::once;
use serde::{Deserialize, Serialize};

/// Causal identity remains authority-only; player projections expose effective numbers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatChangeFact {
    /// Executing body that committed this explicit instruction.
    pub execution: ExecutionId,
    /// Successful installation identity, independent of later queries.
    pub effect: EffectId,
    /// One subject with every nonzero numeric facet.
    pub event: StatChangeEvent,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(in crate::game) struct NumericState {
    generation: u64,
    attack: i64,
    life: i64,
    effects: Vec<Modifier>,
    pilot: Option<pilot::State>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Change {
    Add(i64),
    Set(i64),
    #[serde(skip)]
    SetOriginal,
}

impl Change {
    fn apply(self, before: i64) -> Result<i64> {
        match self {
            Self::Add(amount) => add(before, amount),
            Self::Set(amount) => Ok(amount),
            Self::SetOriginal => Err(invalid("unresolved original stat")),
        }
    }

    const fn operation(self) -> StatOperation {
        match self {
            Self::Add(_) => StatOperation::Add,
            Self::Set(_) | Self::SetOriginal => StatOperation::Set,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Modifier {
    origin: ModifierOrigin,
    effect: u64,
    timestamp: u64,
    execution: u64,
    end: EffectEnd,
    main_live: bool,
    intervals: Vec<TurnInterval>,
    enabled: bool,
    attack: Option<Change>,
    life: Option<Change>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum ModifierOrigin {
    Ability(Arc<EffectOrigin>),
    LimitBreak { material: String },
}

impl Modifier {
    fn active(&self) -> bool {
        self.enabled && (self.main_live || self.intervals.iter().copied().any(TurnInterval::active))
    }

    const fn sets_stat(&self) -> bool {
        matches!(self.attack, Some(Change::Set(_))) || matches!(self.life, Some(Change::Set(_)))
    }
}

impl NumericState {
    fn effective(&self, damage: i64) -> Result<(i64, i64, i64)> {
        let mut effects = self
            .effects
            .iter()
            .filter(|effect| effect.active())
            .collect::<Vec<_>>();
        // Frozen subjects and operands cannot change another layer's applicability or operation.
        effects.sort_by_key(|effect| effect.timestamp);
        let (attack, life) =
            effects
                .into_iter()
                .try_fold((self.attack, self.life), |(attack, life), effect| {
                    Ok::<_, crate::EngineFailure>((
                        apply(effect.attack, attack)?,
                        apply(effect.life, life)?,
                    ))
                })?;
        Ok((
            attack,
            life.checked_sub(damage)
                .ok_or_else(|| invalid("numeric life overflow"))?,
            life,
        ))
    }
}

fn apply(change: Option<Change>, value: i64) -> Result<i64> {
    change.map_or(Ok(value), |change| change.apply(value))
}

// Every possible instruction shares the execution's timestamp, including dead branches.
pub(super) fn check_program(program: &Program) -> Result<()> {
    let mut patches = Vec::new();
    collect_patches(program, &mut patches);
    let shapes = patches.into_iter().map(shape).collect::<Result<Vec<_>>>()?;
    for (index, first) in shapes.iter().enumerate() {
        for second in shapes.iter().skip(index.saturating_add(1)) {
            merge(first.0, second.0)?;
            if matches!(
                (first.1, second.1),
                (
                    Some(Change::Set(_) | Change::SetOriginal),
                    Some(Change::Set(_) | Change::SetOriginal)
                )
            ) {
                return Err(unsupported(
                    "same-timestamp SetLife may capture different damage",
                ));
            }
            merge(first.1, second.1)?;
        }
    }
    Ok(())
}

fn collect_patches<'program>(
    program: &'program Program,
    patches: &mut Vec<&'program CharacteristicPatch>,
) {
    for step in &program.steps {
        match &step.node {
            Node::Instruction { instruction } => match &instruction.action {
                Action::Modify {
                    patch:
                        CharacteristicPatch::AddTrait { .. } | CharacteristicPatch::SetKind { .. },
                    ..
                } => {}
                Action::Modify { patch, .. } => patches.push(patch),
                Action::InstallEffect { effect, .. } => {
                    if let Effect::Continuous { patch, .. } = effect.as_ref() {
                        patches.push(patch);
                    }
                }
                _ => {}
            },
            Node::Control {
                control: control @ Control::Repeat { .. },
            } => {
                if let Some((body, count)) = ir_dice::repeat(control) {
                    collect_patches(body, patches);
                    // Iterations share one timestamp, so repeated SetLife must remain rejected.
                    if count > 1 {
                        collect_patches(body, patches);
                    }
                }
            }
            // A paid continuation resolves in the same execution, so it shares the timestamp.
            Node::Control {
                control:
                    Control::Sequence { body }
                    | Control::May { body, .. }
                    | Control::Pay { on_paid: body, .. },
            } => collect_patches(body, patches),
            Node::Control {
                control:
                    Control::If {
                        then_body,
                        else_body,
                        ..
                    },
            } => {
                collect_patches(then_body, patches);
                if let Some(body) = else_body {
                    collect_patches(body, patches);
                }
            }
            Node::Control {
                control: Control::Mode { modes, .. },
            } => {
                for mode in modes {
                    collect_patches(&mode.body, patches);
                }
            }
            // Either kind branch may run, so both share the execution's timestamp checks.
            Node::Control {
                control:
                    Control::Match {
                        leader_body,
                        follower_body,
                        ..
                    },
            } => {
                collect_patches(leader_body, patches);
                collect_patches(follower_body, patches);
            }
            _ => {}
        }
    }
}

fn shape(patch: &CharacteristicPatch) -> Result<(Option<Change>, Option<Change>)> {
    match patch {
        CharacteristicPatch::Numeric { stat, change } => {
            let change = match change {
                NumericChange::Add { amount } => {
                    AmountPlan::compile(amount)?;
                    Change::Add(0)
                }
                NumericChange::SetOriginal {} => Change::SetOriginal,
                NumericChange::Set { amount } => Change::Set(
                    AmountPlan::compile(amount)?
                        .nonnegative_constant()
                        .ok_or_else(|| unsupported("Set requires a nonnegative constant plan"))?,
                ),
            };
            Ok(match stat {
                Stat::Attack => (Some(change), None),
                Stat::Life => (None, Some(change)),
            })
        }
        CharacteristicPatch::Combined { patches } if !patches.is_empty() => patches
            .iter()
            .try_fold((None, None), |(attack, life), child| {
                let next = shape(child)?;
                Ok((merge(attack, next.0)?, merge(life, next.1)?))
            }),
        _ => Err(unsupported("non-numeric patch")),
    }
}

fn merge(left: Option<Change>, right: Option<Change>) -> Result<Option<Change>> {
    match (left, right) {
        (None, value) | (value, None) => Ok(value),
        (Some(Change::Add(left)), Some(Change::Add(right))) => {
            Ok(Some(Change::Add(add(left, right)?)))
        }
        (Some(Change::SetOriginal), Some(Change::SetOriginal)) => Ok(Some(Change::SetOriginal)),
        (Some(Change::Set(left)), Some(Change::Set(right))) if left == right => {
            Ok(Some(Change::Set(left)))
        }
        _ => Err(unsupported(
            "noncommutative numeric patches at one timestamp",
        )),
    }
}

pub(super) fn check_action(action: &Action) -> Result<()> {
    if matches!(
        action,
        Action::Modify {
            patch: CharacteristicPatch::SetKind { .. },
            ..
        }
    ) {
        return super::kind_change::check_action(action);
    }
    if matches!(
        action,
        Action::Modify {
            patch: CharacteristicPatch::AddTrait { .. },
            ..
        }
    ) {
        return super::grant::check_action(action);
    }
    match action {
        Action::Modify {
            patch,
            expires,
            source,
            ..
        } => {
            check_duration(expires)?;
            if !matches!(source, EffectReference::CurrentInstallation {}) {
                return Err(unsupported("numeric effect reference"));
            }
            check_patch(patch)
        }
        Action::InstallEffect {
            subjects,
            effect,
            duration,
            ..
        } => {
            let Effect::Continuous {
                target,
                condition,
                patch,
                layer,
                timestamp,
                active_zones,
                duration: inner,
                ..
            } = effect.as_ref()
            else {
                return Ok(());
            };
            let InstallationSubjects::Objects { affected, .. } = subjects else {
                return Err(unsupported("continuous installation subjects"));
            };
            if target
                != &(EffectTarget::Dynamic {
                    selector: Selector::Bound {
                        reference: *affected,
                    },
                })
                || *layer != ContinuousLayer::Numeric
                || *timestamp
                    != (TimestampBasis::ProperPlay {
                        execution: ExecutionRef::Current {},
                    })
                || !active_zones.is_empty()
                || inner != duration
                || !matches!(condition, None | Some(Expr::Literal(_)))
                || !literal_adds(patch)
            {
                return Err(unsupported("continuous frozen constant Add shape"));
            }
            check_duration(duration)
        }
        _ => Ok(()),
    }
}

fn literal_adds(patch: &CharacteristicPatch) -> bool {
    match patch {
        CharacteristicPatch::Numeric {
            change: NumericChange::Add {
                amount: Expr::Literal(_),
            },
            ..
        } => true,
        CharacteristicPatch::Combined { patches } => {
            !patches.is_empty() && patches.iter().all(literal_adds)
        }
        _ => false,
    }
}

fn check_duration(duration: &Duration) -> Result<()> {
    if !matches!(
        duration.end,
        DurationEnd::NoTemporalExpiry {}
            | DurationEnd::EndResolution {}
            | DurationEnd::CurrentTurnEnd {}
            | DurationEnd::NextTurnEnd { .. }
            | DurationEnd::SourceZoneExit {
                source: ObjectOperand::SourceHolder {},
                zone: ZoneKind::Field
            }
    ) || duration.anchor != (TimeAnchor::Installation {})
        || duration.usage.is_some()
        || (!duration.intervals.is_empty()
            && (duration.end != (DurationEnd::CurrentTurnEnd {})
                || duration
                    .intervals
                    .iter()
                    .any(|interval| !matches!(interval, Interval::DuringNextTurn { .. }))))
    {
        return Err(unsupported("numeric duration"));
    }
    Ok(())
}

fn check_patch(patch: &CharacteristicPatch) -> Result<()> {
    shape(patch).map(|_| ())
}

impl Game {
    fn numeric_state(&self, id: &str) -> Option<&NumericState> {
        self.state.ir_numeric.get(id).filter(|state| {
            self.state
                .objects
                .get(id)
                .is_some_and(|object| object.generation == state.generation)
        })
    }

    pub(in crate::game) fn add_limit_break_bonus(
        &mut self,
        holder: &str,
        material: &str,
        final_break: bool,
        timestamp: u64,
    ) -> Result<()> {
        let object = self.object(holder)?;
        let maximum = number(&object.state, ObjectNumber::MaxHp)?;
        let mut state = if let Some(state) = self.numeric_state(holder) {
            state.clone()
        } else {
            NumericState {
                generation: object.generation,
                attack: number(&object.state, ObjectNumber::Power)?,
                life: maximum,
                effects: vec![],
                pilot: None,
            }
        };
        let effect = self.state.next_ir_effect;
        self.state.next_ir_effect = effect
            .checked_add(1)
            .ok_or_else(|| invalid("numeric effect identity exhausted"))?;
        state.effects.push(Modifier {
            origin: ModifierOrigin::LimitBreak {
                material: material.into(),
            },
            effect,
            timestamp,
            execution: 0,
            end: EffectEnd::NoTemporalExpiry,
            main_live: true,
            intervals: vec![],
            enabled: true,
            attack: Some(Change::Add(1)),
            life: final_break.then_some(Change::Add(1)),
        });
        self.commit_numeric_state(holder, state)
    }

    pub(in crate::game) fn remove_limit_break_modifiers(
        &mut self,
        holder: &str,
        material: &str,
    ) -> Result<()> {
        if let Some(mut state) = self.numeric_state(holder).cloned() {
            state.effects.retain(|effect| {
                !matches!(&effect.origin, ModifierOrigin::LimitBreak { material: source } if source == material)
            });
            self.commit_numeric_state(holder, state)?;
        }
        Ok(())
    }

    fn commit_numeric_state(&mut self, holder: &str, state: NumericState) -> Result<()> {
        let object = self.object(holder)?;
        let damage = number(&object.state, ObjectNumber::MaxHp)?
            .checked_sub(number(&object.state, ObjectNumber::Hp)?)
            .ok_or_else(|| invalid("numeric damage overflow"))?;
        self.internal_numeric_cache(holder, state.effective(damage)?)?;
        if state.effects.is_empty() && state.pilot.is_none() {
            // Forks share the table: only an actual removal unshares it.
            if self.state.ir_numeric.contains_key(holder) {
                Arc::make_mut(&mut self.state.ir_numeric).remove(holder);
            }
        } else {
            Arc::make_mut(&mut self.state.ir_numeric).insert(holder.into(), state);
        }
        Ok(())
    }

    // Only rule evolution supports timed Add expiry across the change (target-evolution-semantics §3).
    pub(in crate::game) fn numeric_evolution_allowed(
        &self,
        id: &str,
        rule_evolution: bool,
    ) -> Result<()> {
        if self.numeric_state(id).is_some_and(|state| {
            state.effects.iter().any(|effect| {
                let timed_add = rule_evolution
                    && !effect.sets_stat()
                    && matches!(effect.end, EffectEnd::Turn(_) | EffectEnd::NextTurn { .. });
                !effect.intervals.is_empty()
                    || !(effect.end == EffectEnd::NoTemporalExpiry || timed_add)
            })
        }) {
            return Err(unsupported("evolution outside supported numeric layers"));
        }
        Ok(())
    }

    pub(in crate::game) fn numeric_add_base(
        &mut self,
        id: &str,
        attack: i64,
        life: i64,
    ) -> Result<()> {
        let object = self.object(id)?;
        let mut state = self
            .numeric_state(id)
            .cloned()
            .unwrap_or_else(|| NumericState {
                generation: object.generation,
                attack: object.state.number_or_zero(ObjectNumber::Power),
                life: object.state.number_or_zero(ObjectNumber::MaxHp),
                effects: Vec::new(),
                pilot: None,
            });
        state.attack = add(state.attack, attack)?;
        state.life = add(state.life, life)?;
        // CR 5.16.2.1 carries the effective delta across evolution even when a Set masks the base.
        let shift_set = |change, delta| match change {
            Some(Change::Set(value)) => add(value, delta).map(|value| Some(Change::Set(value))),
            _ => Ok(change),
        };
        for effect in &mut state.effects {
            effect.attack = shift_set(effect.attack, attack)?;
            effect.life = shift_set(effect.life, life)?;
        }
        self.commit_numeric_state(id, state)
    }

    pub(super) fn numeric_replace_base(&mut self, id: &str, attack: i64, life: i64) -> Result<()> {
        let object = self.object(id)?;
        let mut state = self
            .numeric_state(id)
            .cloned()
            .unwrap_or_else(|| NumericState {
                generation: object.generation,
                attack,
                life,
                effects: Vec::new(),
                pilot: None,
            });
        state.attack = attack;
        state.life = life;
        self.commit_numeric_state(id, state)
    }

    pub(in crate::game) fn numeric_damage(&mut self, id: &str, amount: i64) -> Result<()> {
        let object = self.object(id)?;
        let maximum = number(&object.state, ObjectNumber::MaxHp)?;
        let damage = maximum
            .checked_sub(number(&object.state, ObjectNumber::Hp)?)
            .and_then(|damage| damage.checked_add(amount))
            .ok_or_else(|| invalid("numeric damage overflow"))?;
        let after = if let Some(state) = self.numeric_state(id) {
            state.effective(damage)?
        } else {
            (
                number(&object.state, ObjectNumber::Power)?,
                maximum
                    .checked_sub(damage)
                    .ok_or_else(|| invalid("numeric life overflow"))?,
                maximum,
            )
        };
        self.internal_numeric_cache(id, after)
    }

    pub(in crate::game) fn internal_numeric_active(&self) -> bool {
        self.internal_cost_active()
            || !self.prepared.is_empty()
            || self.state.ir_numeric.iter().any(|(id, state)| {
                self.state
                    .objects
                    .get(id)
                    .is_some_and(|object| object.generation == state.generation)
            })
    }

    pub(in crate::game) fn internal_numeric_stat(
        &self,
        id: impl Locate,
        stat: Stat,
    ) -> Result<i64> {
        let slot = self.locate(id)?;
        let object = self.object(slot)?;
        if object.zone != "field" || !self.object_type(slot)?.contains("フォロワー") {
            return Err(unsupported("numeric reads require field followers"));
        }
        let attack = number(&object.state, ObjectNumber::Power)?;
        let life = number(&object.state, ObjectNumber::Hp)?;
        let effective = if let Some(state) = self
            .state
            .ir_numeric
            .get(self.slot_id(slot)?)
            .filter(|state| state.generation == object.generation)
        {
            let damage = number(&object.state, ObjectNumber::MaxHp)?
                .checked_sub(life)
                .ok_or_else(|| invalid("numeric damage overflow"))?;
            let computed = state.effective(damage)?;
            (computed.0, computed.1)
        } else {
            (attack, life)
        };
        Ok(match stat {
            Stat::Attack => effective.0,
            Stat::Life => effective.1,
        })
    }

    pub(super) fn internal_modify(
        &mut self,
        execution: &mut Execution,
        instruction: &Instruction,
    ) -> Result<()> {
        if matches!(
            instruction.action,
            Action::Modify {
                patch: CharacteristicPatch::SetKind { .. },
                ..
            }
        ) {
            return self.internal_modify_kind(execution, instruction);
        }
        if matches!(
            instruction.action,
            Action::Modify {
                patch: CharacteristicPatch::AddTrait { .. },
                ..
            }
        ) {
            return self.internal_grant(execution, instruction);
        }
        self.internal_modify_options(execution, instruction, true, true, None)
    }

    pub(super) fn internal_modify_chosen(
        &mut self,
        execution: &mut Execution,
        instruction: &Instruction,
        subjects: Vec<ObjectRef>,
    ) -> Result<()> {
        self.internal_modify_options(execution, instruction, true, true, Some(subjects))
    }

    pub(super) fn internal_install_continuous(
        &mut self,
        execution: &mut Execution,
        instruction: &Instruction,
    ) -> Result<()> {
        let Action::InstallEffect {
            subjects: InstallationSubjects::Objects { objects, .. },
            effect,
            duration,
            ..
        } = &instruction.action
        else {
            return Err(unsupported("continuous installation"));
        };
        let Effect::Continuous {
            patch, condition, ..
        } = effect.as_ref()
        else {
            return Err(unsupported("continuous effect"));
        };
        let mut lowered = instruction.clone();
        lowered.action = Action::Modify {
            subjects: objects.clone(),
            patch: patch.clone(),
            expires: duration.clone(),
            source: EffectReference::CurrentInstallation {},
        };
        let enabled = !matches!(condition, Some(Expr::Literal(Bool(false))));
        self.internal_modify_options(execution, &lowered, false, enabled, None)?;
        let Some(InstructionOutcome::Modified { subjects, .. }) =
            execution.receipts.remove(&instruction.receipt)
        else {
            return Err(invalid("missing continuous installation outcome"));
        };
        execution
            .receipts
            .insert(instruction.receipt, InstructionOutcome::Installed(subjects));
        Ok(())
    }

    /// The same modifications follow a card across EX, Resolution and Field rule movements.
    pub(in crate::game::internal) fn internal_numeric_rule_carry(
        &mut self,
        holder: &str,
        before: u64,
        generation: u64,
    ) {
        // Forks share the table: only a carried state unshares it.
        if self
            .state
            .ir_numeric
            .get(holder)
            .is_some_and(|state| state.generation == before)
            && let Some(state) = Arc::make_mut(&mut self.state.ir_numeric).get_mut(holder)
        {
            state.generation = generation;
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Freezing, planning and committing form one atomic numeric instruction."
    )]
    fn internal_modify_options(
        &mut self,
        execution: &mut Execution,
        instruction: &Instruction,
        emit: bool,
        enabled: bool,
        chosen: Option<Vec<ObjectRef>>,
    ) -> Result<()> {
        let Action::Modify {
            subjects,
            patch,
            expires,
            ..
        } = &instruction.action
        else {
            return Err(unsupported("numeric action"));
        };
        let subjects = match chosen {
            Some(members) => members,
            None => execution.objects(self, subjects)?,
        };
        check_patch(patch)?;
        let (attack, life) = changes(execution, self, patch)?;
        let end = EffectEnd::at(self, execution, &expires.end)?;
        let origin = Arc::new(EffectOrigin::capture(self, execution, &instruction.source)?);
        let effect = EffectId(self.state.next_ir_effect);
        let mut plans = Vec::new();
        for subject in subjects {
            let id = execution.object_id(subject)?;
            let object = self.object(id)?;
            if object.generation != subject.generation.0 {
                continue;
            }
            // EX followers keep their modifications when they later enter the field (CR 4.8.3.3).
            if !matches!(object.zone.as_str(), "field" | "ex") {
                return Err(unsupported(
                    "numeric subjects must be field or EX followers",
                ));
            }
            // R-0020: absent stats cannot receive a new modifier, even when old values survive.
            if !self.object_type(id)?.contains("フォロワー") {
                continue;
            }
            let before_attack = number(&object.state, ObjectNumber::Power)?;
            let before_life = number(&object.state, ObjectNumber::Hp)?;
            let maximum = number(&object.state, ObjectNumber::MaxHp)?;
            let damage = maximum
                .checked_sub(before_life)
                .ok_or_else(|| invalid("numeric damage overflow"))?;
            let mut state = self
                .state
                .ir_numeric
                .get(id)
                .filter(|state| state.generation == subject.generation.0)
                .cloned()
                .unwrap_or_else(|| NumericState {
                    generation: subject.generation.0,
                    attack: before_attack,
                    life: maximum,
                    effects: Vec::new(),
                    pilot: None,
                });
            let printed = |change, field: &str| {
                if change == Some(Change::SetOriginal) {
                    let value = super::cost::printed_cost(&self.face(id)?[field])?;
                    Ok(Some(Change::Set(value)))
                } else {
                    Ok::<_, crate::EngineFailure>(change)
                }
            };
            let attack = printed(attack, "power")?;
            let life = printed(life, "hp")?;
            let adjusted_life = match life {
                Some(Change::Set(value)) => Some(Change::Set(add(value, damage)?)),
                value => value,
            };
            state.effects.push(Modifier {
                origin: ModifierOrigin::Ability(Arc::clone(&origin)),
                effect: effect.0,
                timestamp: execution.timestamp,
                execution: execution.id.0,
                end,
                main_live: true,
                intervals: expires
                    .intervals
                    .iter()
                    .map(|interval| TurnInterval::at(self, execution, interval))
                    .collect::<Result<Vec<_>>>()?,
                enabled,
                attack,
                life: adjusted_life,
            });
            let after = state.effective(damage)?;
            let facets = [
                (Stat::Attack, before_attack, after.0, attack),
                (Stat::Life, before_life, after.1, life),
            ]
            .into_iter()
            .filter(|(_, before, after, _)| before != after)
            .map(|(property, before, after, change)| {
                Ok(StatDelta {
                    property,
                    before: Int(before),
                    after: Int(after),
                    delta: Int(after
                        .checked_sub(before)
                        .ok_or_else(|| invalid("numeric delta overflow"))?),
                    operation: change
                        .ok_or_else(|| invalid("missing numeric operation"))?
                        .operation(),
                })
            })
            .collect::<Result<Vec<_>>>()?;
            let mut facets = facets.into_iter();
            let facets = facets.next().map(|first| NonEmpty {
                first,
                rest: facets.collect(),
            });
            plans.push((id.to_owned(), subject, state, after, facets));
        }
        let change_before = SnapshotId(self.state.ir_epoch);
        let installed = !plans.is_empty();
        if installed {
            self.state.next_ir_effect = self
                .state
                .next_ir_effect
                .checked_add(1)
                .ok_or_else(|| invalid("numeric effect identities exhausted"))?;
            self.state.ir_epoch = self
                .state
                .ir_epoch
                .checked_add(1)
                .ok_or_else(|| invalid("numeric commit identities exhausted"))?;
        }
        let installed_subjects = plans.iter().map(|(_, subject, ..)| *subject).collect();
        let mut changes = Vec::new();
        for (id, subject, state, after, facets) in plans {
            Arc::make_mut(&mut self.state.ir_numeric).insert(id.clone(), state);
            self.internal_numeric_cache(&id, after)?;
            if emit && let Some(facets) = facets {
                if once(&facets.first)
                    .chain(&facets.rest)
                    .any(|facet| facet.delta.0 > 0)
                {
                    self.object_mut(&id)?
                        .state
                        .set_flag(Flag::StatsIncreasedThisTurn, true);
                }
                let fact = StatChangeFact {
                    execution: execution.id,
                    effect,
                    event: StatChangeEvent {
                        subject: RuntimeHolder::Object { object: subject },
                        facets,
                        reason: StatChangeReason::Instruction,
                        commit: CommitId(self.state.ir_epoch),
                        instruction: Some(instruction.id),
                    },
                };
                changes.push(EventPayload::StatChange {
                    event: fact.event.clone(),
                });
                execution.record_fact(self, Fact::StatChange(fact));
            }
        }
        self.internal_change_events(&changes, &execution.frame().cause, change_before)?;
        execution.receipts.insert(
            instruction.receipt,
            InstructionOutcome::Modified {
                effect: installed.then_some(effect),
                subjects: installed_subjects,
            },
        );
        Ok(())
    }

    /// Layers belong to one generation; a moved target never carries them into a new one.
    pub(in crate::game) fn internal_numeric_cleanup(&mut self) -> Result<()> {
        self.internal_cost_cleanup();
        self.internal_kind_cleanup();
        let current = |objects: &ObjectTable, id: &str, numeric: &NumericState| {
            objects
                .get(id)
                .is_some_and(|object| object.generation == numeric.generation)
        };
        if self
            .state
            .ir_numeric
            .iter()
            .any(|(id, numeric)| !current(&self.state.objects, id, numeric))
        {
            let state = &mut *self.state;
            Arc::make_mut(&mut state.ir_numeric)
                .retain(|id, numeric| current(&state.objects, id, numeric));
        }
        let expired = self
            .state
            .ir_numeric
            .values()
            .flat_map(|state| &state.effects)
            .filter(|effect| effect.end.source_expired(self))
            .map(|effect| effect.effect)
            .collect::<Vec<_>>();
        self.internal_numeric_expire(|effect| expired.contains(&effect.effect), None)
    }

    pub(super) fn internal_numeric_end_resolution(&mut self, execution: ExecutionId) -> Result<()> {
        self.internal_numeric_expire(
            |effect| effect.end == EffectEnd::EndResolution && effect.execution == execution.0,
            None,
        )
    }

    pub(in crate::game) fn internal_numeric_end_turn(&mut self, turn: u64) -> Result<()> {
        self.internal_cost_end_turn(turn);
        self.internal_kind_end_turn(turn);
        self.internal_numeric_cleanup()?;
        self.internal_pilot_end_turn(turn)?;
        self.internal_numeric_expire(|effect| effect.end == EffectEnd::Turn(turn), Some(turn))
    }

    pub(in crate::game) fn internal_numeric_begin_turn(&mut self) -> Result<()> {
        let turn = self.state.schedule.current()?;
        let player = super::player_id(self.active())?.seat;
        for state in Arc::make_mut(&mut self.state.ir_numeric).values_mut() {
            for effect in &mut state.effects {
                effect.end.begin(turn, player);
                for interval in &mut effect.intervals {
                    interval.begin(turn, player);
                }
            }
        }
        let mut plans = Vec::new();
        for (id, state) in self.state.ir_numeric.iter() {
            let object = self.object(id)?;
            let damage = number(&object.state, ObjectNumber::MaxHp)?
                .checked_sub(number(&object.state, ObjectNumber::Hp)?)
                .ok_or_else(|| invalid("numeric damage overflow"))?;
            plans.push((id.clone(), state.effective(damage)?));
        }
        for (id, after) in plans {
            self.internal_numeric_cache(&id, after)?;
        }
        Ok(())
    }

    fn internal_numeric_expire(
        &mut self,
        expired: impl Fn(&Modifier) -> bool,
        turn: Option<u64>,
    ) -> Result<()> {
        let mut plans = Vec::new();
        for (id, state) in self.state.ir_numeric.iter() {
            let mut remaining = state.clone();
            for effect in &mut remaining.effects {
                if expired(effect) {
                    effect.main_live = false;
                }
                if let Some(turn) = turn {
                    for interval in &mut effect.intervals {
                        interval.finish(turn);
                    }
                }
            }
            remaining.effects.retain(|effect| {
                effect.main_live || effect.intervals.iter().copied().any(TurnInterval::pending)
            });
            if remaining.effects == state.effects {
                continue;
            }
            let object = self.object(id)?;
            // Materialized max/current life carry damage, never the original base characteristics.
            let damage = number(&object.state, ObjectNumber::MaxHp)?
                .checked_sub(number(&object.state, ObjectNumber::Hp)?)
                .ok_or_else(|| invalid("numeric damage overflow"))?;
            let after = remaining.effective(damage)?;
            plans.push((id.clone(), remaining, after));
        }
        for (id, remaining, after) in plans {
            self.internal_numeric_cache(&id, after)?;
            if remaining.effects.is_empty() && remaining.pilot.is_none() {
                Arc::make_mut(&mut self.state.ir_numeric).remove(&id);
            } else {
                Arc::make_mut(&mut self.state.ir_numeric).insert(id, remaining);
            }
        }
        Ok(())
    }

    fn internal_numeric_cache(
        &mut self,
        id: &str,
        (attack, life, maximum): (i64, i64, i64),
    ) -> Result<()> {
        let object = self.object_mut(id)?;
        object.state.set_number(ObjectNumber::Power, attack);
        object.state.set_number(ObjectNumber::Hp, life);
        object.state.set_number(ObjectNumber::MaxHp, maximum);
        Ok(())
    }
}

fn changes(
    execution: &Execution,
    game: &Game,
    patch: &CharacteristicPatch,
) -> Result<(Option<Change>, Option<Change>)> {
    match patch {
        CharacteristicPatch::Numeric { stat, change } => {
            let change = match change {
                NumericChange::SetOriginal {} => Change::SetOriginal,
                NumericChange::Add { amount } => Change::Add(execution.integer(game, amount)?.0),
                NumericChange::Set { amount } => {
                    let value = execution.integer(game, amount)?.0;
                    if value < 0 {
                        return Err(invalid("negative Set operand"));
                    }
                    Change::Set(value)
                }
            };
            Ok(match stat {
                Stat::Attack => (Some(change), None),
                Stat::Life => (None, Some(change)),
            })
        }
        CharacteristicPatch::Combined { patches } => {
            patches
                .iter()
                .try_fold((None, None), |(attack, life), child| {
                    let next = changes(execution, game, child)?;
                    Ok((merge(attack, next.0)?, merge(life, next.1)?))
                })
        }
        _ => Err(unsupported("non-numeric patch")),
    }
}

fn number(state: &ObjectState, field: ObjectNumber) -> Result<i64> {
    state
        .number(field)
        .ok_or_else(|| invalid("missing numeric characteristic"))
}

fn add(left: i64, right: i64) -> Result<i64> {
    left.checked_add(right)
        .ok_or_else(|| invalid("numeric addition overflow"))
}

impl Game {
    pub(super) fn observed_numeric_effects(
        &self,
        perspective: Viewer,
        holder: &str,
    ) -> Result<Vec<InstalledEffect>> {
        use crate::game::player::observation::{InstalledChange, NumberChange};
        let Some(state) = self.numeric_state(holder) else {
            return Ok(vec![]);
        };
        let change = |value| match value {
            Change::Add(amount) => Ok(NumberChange::Add(amount)),
            Change::Set(amount) => Ok(NumberChange::Set(amount)),
            Change::SetOriginal => Err(invalid("unresolved original stat")),
        };
        let mut result = Vec::new();
        if let Some(pilot) = &state.pilot {
            result.push(pilot.observed(self, perspective)?);
        }
        for effect in &state.effects {
            let ModifierOrigin::Ability(origin) = &effect.origin else {
                continue;
            };
            result.push(InstalledEffect {
                source: origin.observed(self, perspective),
                expires: effect.end.observed()?,
                main_live: effect.main_live,
                intervals: effect
                    .intervals
                    .iter()
                    .copied()
                    .map(TurnInterval::observed)
                    .collect::<Result<Vec<_>>>()?
                    .into_iter()
                    .flatten()
                    .collect(),
                active: effect.active(),
                change: InstalledChange::Numeric {
                    attack: effect.attack.map(change).transpose()?,
                    life: effect.life.map(change).transpose()?,
                },
            });
        }
        Ok(result)
    }
}
