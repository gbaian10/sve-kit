use super::super::number_plan::CostConditionPlan;
use super::super::observation::EffectOrigin;
use super::super::{Execution, InstructionOutcome, player_id};
use super::{Ability, Game, Located, Result, invalid, seat_name, triggers, unsupported};
use crate::game::internal::duration::{EffectEnd, TurnInterval};
use crate::game::object_state::ObjectNumber;
use crate::game::object_table::ObjectSlot;
use crate::game::player::Viewer;
use crate::game::player::observation::InstalledEffect;
use crate::ir::public_numbers;
use crate::ir::static_declarations::{self, Family};
use crate::ir::{
    AbilityKind, AbilityOrigin, AbilityQualification, Action, Bool, CostChange, CostKind, CostSpec,
    Duration, DurationEnd, Effect, EffectReference, Expr, InstallationSubjects, InstallationTime,
    Instruction, Int, Interval, Nat, ObjectOperand, PlayerId, PlayerRef, PlayerRelation, Resource,
    ResourceOperation, SelectionView, Selector, TimeAnchor, UsageScope, ZoneKind,
};
use crate::ir::{MovementReceiptList, ObjectRef};
use alloc::borrow::Cow;
use core::slice::from_ref;

#[derive(Clone, Debug)]
pub(in crate::game::internal) struct InstalledCost {
    origin: EffectOrigin,
    id: u64,
    controller: PlayerId,
    players: Vec<PlayerId>,
    kind: CostKind,
    subjects: Selector,
    members: Option<Vec<ObjectRef>>,
    change: CostChange,
    end: EffectEnd,
    intervals: Vec<TurnInterval>,
    limited: bool,
}

fn check_change(change: &CostChange) -> Result<()> {
    match change {
        CostChange::Delta {
            amount: Expr::Literal(_),
        } => Ok(()),
        CostChange::Set {
            amount: Expr::Literal(Int(amount)),
        } if *amount >= 0 => Ok(()),
        _ => Err(unsupported("fixed player cost change")),
    }
}

fn check_subjects(kind: CostKind, subjects: &Selector) -> Result<()> {
    match subjects {
        Selector::Union { sets } if !sets.is_empty() => {
            for set in sets {
                check_subjects(kind, set)?;
            }
            Ok(())
        }
        Selector::Zone {
            players,
            zone,
            view: SelectionView::Current {},
            binding,
            predicate,
        } if players.relative_to == (PlayerRef::Controller {})
            && match kind {
                CostKind::Play => matches!(
                    zone,
                    ZoneKind::Hand | ZoneKind::Ex | ZoneKind::Cemetery | ZoneKind::Banish
                ),
                CostKind::QuickActivation => {
                    matches!(
                        zone,
                        ZoneKind::Field | ZoneKind::Hand | ZoneKind::Cemetery | ZoneKind::Ex
                    ) && players.relation == PlayerRelation::SelfPlayer
                        && predicate.as_ref() == &Expr::Literal(Bool(true))
                }
                CostKind::Evolution => false,
            } =>
        {
            super::selection::check_predicate(predicate, *binding, false)
        }
        Selector::MoveAfter { .. }
        | Selector::MoveAfterAll {
            receipts: MovementReceiptList::Move { .. },
            ..
        } if kind == CostKind::Play => Ok(()),
        _ => Err(unsupported("player cost filter")),
    }
}

fn check_play_change(kind: CostKind, change: &CostChange) -> Result<()> {
    check_change(change)?;
    if kind == CostKind::QuickActivation
        && !matches!(change, CostChange::Delta { amount: Expr::Literal(Int(delta)) } if *delta < 0)
    {
        return Err(unsupported("Quick activation cost reduction"));
    }
    Ok(())
}

fn check_duration(duration: &Duration, installed: bool) -> Result<()> {
    if duration.anchor != (TimeAnchor::Installation {}) {
        return Err(unsupported("player cost lifetime"));
    }
    if !(duration.intervals.is_empty()
        || installed
            && matches!(duration.intervals.as_slice(),
        [Interval::DuringNextTurn { player }] if matches!(&duration.end,
            DurationEnd::NextTurnEnd { player: end } if end == player)))
    {
        return Err(unsupported("player cost lifetime"));
    }
    if let Some(limit) = &duration.usage
        && (!installed
            || limit.count != Nat(1)
            || limit.scope
                != (UsageScope::SharedPlayer {
                    player: PlayerRef::Controller {},
                    effect: EffectReference::CurrentInstallation {},
                }))
    {
        return Err(unsupported("player cost quota"));
    }
    match &duration.end {
        DurationEnd::NoTemporalExpiry {} => Ok(()),
        DurationEnd::CurrentTurnEnd {} | DurationEnd::NextTurnEnd { .. } if installed => Ok(()),
        DurationEnd::While { predicate } if !installed => {
            CostConditionPlan::compile(predicate, false).map(|_plan| ())
        }
        _ => Err(unsupported("player cost lifetime")),
    }
}

pub(super) fn check(located: &Located<Ability>, declarations: &[Effect]) -> Result<()> {
    let ability = &located.node;
    if ability.kind != AbilityKind::Static
        || !matches!(ability.source.origin, AbilityOrigin::Printed { .. })
        || ability.declarations.is_empty()
        || ability.active_zones != [ZoneKind::Field]
        || ability.qualification != AbilityQualification::Ordinary
        || ability.source.holder != (ObjectOperand::SourceHolder {})
        || ability.source.controller != (PlayerRef::Controller {})
        || ability.play.is_some()
        || ability.trigger.is_some()
        || ability.body.is_some()
        || !ability.event_captures.is_empty()
    {
        return Err(unsupported("static player cost header"));
    }
    for effect in declarations {
        if let Effect::CostModifier {
            kind: CostKind::Evolution,
            subjects,
            change: CostChange::Delta { amount },
            duration,
            usage: None,
        } = effect
        {
            if !matches!(subjects,Selector::Objects{objects} if objects.as_slice()==[ObjectOperand::SourceHolder{}])
                || !public_numbers::check(amount)
                || !matches!(duration.end, DurationEnd::NoTemporalExpiry {})
            {
                return Err(unsupported("static source evolution cost"));
            }
            check_duration(duration, false)?;
            continue;
        }
        let Effect::CostModifier {
            kind: kind @ (CostKind::Play | CostKind::QuickActivation),
            subjects,
            change,
            duration,
            usage: None,
        } = effect
        else {
            return Err(unsupported("static player cost declaration"));
        };
        check_subjects(*kind, subjects)?;
        check_play_change(*kind, change)?;
        check_duration(duration, false)?;
    }
    Ok(())
}

pub(in crate::game::internal) fn check_install(action: &Action) -> Result<()> {
    let Action::InstallEffect {
        subjects: InstallationSubjects::Players { players, .. },
        capture: InstallationTime::InstructionStart,
        effect,
        duration,
    } = action
    else {
        return Err(unsupported("player cost installation"));
    };
    let Effect::CostModifier {
        kind: kind @ (CostKind::Play | CostKind::QuickActivation),
        subjects,
        change,
        duration: inner,
        usage: None,
    } = effect.as_ref()
    else {
        return Err(unsupported("player cost effect"));
    };
    if players.relative_to != (PlayerRef::Controller {}) || inner != duration {
        return Err(unsupported("player cost context"));
    }
    // One shared quota per installation would be spent by whichever player plays first.
    if duration.usage.is_some()
        && !matches!(
            players.relation,
            PlayerRelation::SelfPlayer | PlayerRelation::Opponents
        )
    {
        return Err(unsupported("player cost quota across players"));
    }
    check_subjects(*kind, subjects)?;
    check_play_change(*kind, change)?;
    check_duration(duration, true)
}

fn matches(
    game: &Game,
    execution: &Execution,
    subjects: &Selector,
    holder: &str,
    origin: ZoneKind,
) -> Result<bool> {
    match subjects {
        Selector::Union { sets } => {
            for set in sets {
                if matches(game, execution, set, holder, origin)? {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        Selector::Zone {
            players,
            zone,
            binding,
            predicate,
            ..
        } => Ok(*zone == origin
            && execution
                .players(game, players)?
                .contains(&player_id(&game.object(holder)?.controller)?)
            && super::super::conditions::candidate::matches_play_cost(
                &super::super::conditions::ConditionPlan::compile(
                    predicate,
                    *binding,
                    super::super::conditions::Policy::Selection,
                )?
                .prepare(None)?,
                game,
                holder,
            )?),
        _ => Err(unsupported("player cost selector")),
    }
}

fn apply(change: &CostChange, base: &mut i64, delta: &mut i64) -> Result<()> {
    match change {
        CostChange::Delta {
            amount: Expr::Literal(Int(amount)),
        } => {
            *delta = delta
                .checked_add(*amount)
                .ok_or_else(|| invalid("play cost overflow"))?;
        }
        CostChange::Set {
            amount: Expr::Literal(Int(amount)),
        } => *base = *amount,
        _ => return Err(unsupported("player cost change")),
    }
    Ok(())
}

impl Game {
    pub(in crate::game::internal) fn observed_player_costs(
        &self,
        perspective: Viewer,
        player: Viewer,
    ) -> Result<Vec<InstalledEffect>> {
        use crate::game::player::observation::{InstalledChange, InstalledEffect, NumberChange};
        self.card_runtime
            .other_costs
            .iter()
            .filter(|effect| {
                effect.players.contains(&player.player())
                    && (perspective.player() == effect.controller
                        || effect.origin.observed(self, perspective).is_some())
            })
            .map(|effect| {
                let change = match effect.change {
                    CostChange::Delta {
                        amount: Expr::Literal(amount),
                    } => NumberChange::Add(amount.0),
                    CostChange::Set {
                        amount: Expr::Literal(amount),
                    } => NumberChange::Set(amount.0),
                    _ => return Err(invalid("unadmitted installed cost")),
                };
                let live = !effect.end.source_expired(self);
                Ok(InstalledEffect {
                    source: effect.origin.observed(self, perspective),
                    expires: effect.end.observed()?,
                    main_live: live && effect.intervals.is_empty(),
                    intervals: effect
                        .intervals
                        .iter()
                        .map(|interval| interval.observed())
                        .collect::<Result<Vec<_>>>()?
                        .into_iter()
                        .flatten()
                        .collect(),
                    active: live
                        && (effect.intervals.is_empty()
                            || effect.intervals.iter().any(|interval| interval.active())),
                    change: InstalledChange::PlayerCost {
                        change,
                        limited: effect.limited,
                    },
                })
            })
            .collect()
    }

    pub(in crate::game::internal) fn internal_install_player_cost(
        &mut self,
        execution: &mut Execution,
        instruction: &Instruction,
    ) -> Result<()> {
        check_install(&instruction.action)?;
        let Action::InstallEffect {
            subjects: InstallationSubjects::Players { players, .. },
            effect,
            duration,
            ..
        } = &instruction.action
        else {
            return Err(unsupported("player cost installation"));
        };
        let Effect::CostModifier {
            kind,
            subjects,
            change,
            ..
        } = effect.as_ref()
        else {
            return Err(unsupported("player cost effect"));
        };
        let end = EffectEnd::at(self, execution, &duration.end)?;
        let intervals = duration
            .intervals
            .iter()
            .map(|interval| TurnInterval::at(self, execution, interval))
            .collect::<Result<Vec<_>>>()?;
        let players = execution.players(self, players)?;
        let id = self.state.next_ir_effect;
        self.state.next_ir_effect = id
            .checked_add(1)
            .ok_or_else(|| invalid("cost identities exhausted"))?;
        let members = if matches!(
            subjects,
            Selector::MoveAfter { .. } | Selector::MoveAfterAll { .. }
        ) {
            Some(execution.objects(self, subjects)?)
        } else {
            None
        };
        let origin = EffectOrigin::capture(self, execution, &instruction.source)?;
        self.card_runtime.other_costs.push(InstalledCost {
            origin,
            id,
            controller: execution.context.controller,
            players,
            kind: *kind,
            subjects: subjects.clone(),
            members,
            change: change.clone(),
            end,
            intervals,
            limited: duration.usage.is_some(),
        });
        execution
            .receipts
            .insert(instruction.receipt, InstructionOutcome::Installed(vec![]));
        Ok(())
    }
    pub(in crate::game::internal) fn internal_matching_player_costs(
        &self,
        execution: &Execution,
    ) -> Result<Vec<u64>> {
        let origin = execution
            .play_origin
            .ok_or_else(|| invalid("missing play origin"))?;
        self.matching_player_costs(execution, CostKind::Play, origin)
    }

    fn matching_player_costs(
        &self,
        execution: &Execution,
        kind: CostKind,
        origin: ZoneKind,
    ) -> Result<Vec<u64>> {
        let mut ids = Vec::new();
        let holder = &execution.context.source;
        for cost in &self.card_runtime.other_costs {
            if cost.kind != kind
                || matches!(cost.end, EffectEnd::Turn(turn) if self.state.schedule.current()? != turn)
                || (!cost.intervals.is_empty()
                    && !cost.intervals.iter().any(|interval| interval.active()))
                || !cost.players.contains(&execution.context.controller)
            {
                continue;
            }
            let mut provider = execution.clone();
            provider.context.controller = cost.controller;
            let matched = if let Some(members) = &cost.members {
                let source = execution
                    .play_origin_object
                    .map_or_else(|| execution.reference(self, holder), Ok)?;
                members.contains(&source)
            } else {
                matches(self, &provider, &cost.subjects, holder, origin)?
            };
            if matched {
                ids.push(cost.id);
            }
        }
        Ok(ids)
    }
    pub(in crate::game) fn internal_player_cost_begin_turn(&mut self) -> Result<()> {
        let turn = self.state.schedule.current()?;
        let player = player_id(self.active())?.seat;
        for cost in &mut self.card_runtime.other_costs {
            cost.end.begin(turn, player);
            for interval in &mut cost.intervals {
                interval.begin(turn, player);
            }
        }
        Ok(())
    }
    // Borrowing the runtime mutably retires its derived facts, so look before removing.
    pub(in crate::game::internal) fn internal_player_cost_end_turn(&mut self, turn: u64) {
        let ends = |cost: &InstalledCost| cost.end == EffectEnd::Turn(turn);
        if self.card_runtime.other_costs.iter().any(ends) {
            self.card_runtime.other_costs.retain(|cost| !ends(cost));
        }
    }
    pub(in crate::game::internal) fn internal_consume_player_costs(&mut self, ids: &[u64]) {
        let consumed = |cost: &InstalledCost| cost.limited && ids.contains(&cost.id);
        if self.card_runtime.other_costs.iter().any(consumed) {
            self.card_runtime.other_costs.retain(|cost| !consumed(cost));
        }
    }
    // `printed_cost_is_final` must rule out every play-cost input read here.
    pub(super) fn internal_other_play_cost_parts(
        &self,
        execution: &Execution,
        mut base: i64,
        mut delta: i64,
    ) -> Result<(i64, i64)> {
        let holder = &execution.context.source;
        (base, delta) = self.internal_installed_play_parts(holder, base, delta)?;
        let origin = execution
            .play_origin
            .ok_or_else(|| invalid("missing play origin"))?;
        let matching = self.matching_player_costs(execution, CostKind::Play, origin)?;
        self.player_cost_parts(execution, CostKind::Play, origin, &matching, base, delta)
    }

    /// Whether the field object at `source` has a cost declaration `player_cost_parts` reads.
    fn declares_field_cost(&self, source: ObjectSlot) -> Result<bool> {
        Ok(self.effective_printing_loaded(source)?
            && self
                .internal_local_abilities(source)?
                .iter()
                .any(|ability| cost_declaration(&ability.node)))
    }

    /// Whether no Quick activation reduction can apply: neither an installed one nor a static
    /// cost declaration on the field. `internal_quick_activation_payment` then keeps the costs.
    pub(super) fn quick_activation_reductions_absent(&self) -> Result<bool> {
        if self
            .card_runtime
            .other_costs
            .iter()
            .any(|cost| cost.kind == CostKind::QuickActivation)
        {
            return Ok(false);
        }
        for source in self.field_slots() {
            if self.declares_field_cost(source?)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    // `quick_activation_reductions_absent` must rule out every reduction read here.
    pub(super) fn internal_quick_activation_payment<'cost>(
        &self,
        execution: &Execution,
        costs: &'cost CostSpec,
    ) -> Result<(Cow<'cost, CostSpec>, Vec<u64>)> {
        let holder = &execution.context.source;
        let origin = match self.object(holder)?.zone.as_str() {
            "field" => ZoneKind::Field,
            "hand" => ZoneKind::Hand,
            "cemetery" => ZoneKind::Cemetery,
            "ex" => ZoneKind::Ex,
            _ => return Err(unsupported("Quick activation cost origin")),
        };
        let matching = self.matching_player_costs(execution, CostKind::QuickActivation, origin)?;
        let (_, delta) = self.player_cost_parts(
            execution,
            CostKind::QuickActivation,
            origin,
            &matching,
            0,
            0,
        )?;
        if delta == 0 {
            return Ok((Cow::Borrowed(costs), matching));
        }
        let mut remaining = delta
            .checked_neg()
            .ok_or_else(|| invalid("Quick cost overflow"))?;
        let mut quote = costs.clone();
        let CostSpec::Ordered { steps } = &mut quote else {
            return Err(unsupported("Quick cost plan"));
        };
        for step in steps {
            if let Action::Resource {
                resource: Resource::PpCurrent,
                operation: ResourceOperation::Pay,
                amount,
                ..
            } = &mut step.instruction.action
            {
                let current = execution.integer(self, amount)?.0;
                if current < 0 {
                    return Err(invalid("negative printed Quick PP cost"));
                }
                let saved = remaining.min(current);
                remaining = remaining.saturating_sub(saved);
                *amount = Expr::Literal(Int(current.saturating_sub(saved)));
            }
        }
        Ok((Cow::Owned(quote), matching))
    }

    // `printed_cost_is_final` and `quick_activation_reductions_absent` must rule out
    // every input read here.
    fn player_cost_parts(
        &self,
        execution: &Execution,
        kind: CostKind,
        origin: ZoneKind,
        matching: &[u64],
        mut base: i64,
        mut delta: i64,
    ) -> Result<(i64, i64)> {
        let holder = &execution.context.source;
        for source in self.field_slots() {
            let source = source?;
            if !self.effective_printing_loaded(source)? {
                continue;
            }
            let local = self.internal_local_abilities(source)?;
            let mut abilities = local
                .iter()
                .filter(|ability| cost_declaration(&ability.node))
                .peekable();
            if abilities.peek().is_none() {
                continue;
            }
            let provider = self.provider_execution(source, Some(execution))?;
            for ability in abilities {
                for effect in &ability.node.declarations {
                    let Effect::CostModifier {
                        kind: effect_kind,
                        subjects,
                        change,
                        duration,
                        ..
                    } = effect
                    else {
                        if static_declarations::family(effect).is_some() {
                            continue;
                        }
                        return Err(unsupported("static cost declaration"));
                    };
                    if kind != *effect_kind || ability.node.active_zones != [ZoneKind::Field] {
                        continue;
                    }
                    if let DurationEnd::While { predicate } = &duration.end
                        && !CostConditionPlan::compile(predicate, false)?
                            .evaluate(&provider, self)?
                    {
                        continue;
                    }
                    if matches(self, &provider, subjects, holder, origin)? {
                        apply(change, &mut base, &mut delta)?;
                    }
                }
            }
        }
        for cost in &self.card_runtime.other_costs {
            if matching.contains(&cost.id) {
                apply(&cost.change, &mut base, &mut delta)?;
            }
        }
        Ok((base, delta))
    }
}

impl Game {
    /// Whether the menu can skip the probe: the printed play cost exceeds PP and no input of
    /// `quote_card_cost` can change it. `false` leaves the decision to the probe.
    pub(super) fn intrinsic_play_unaffordable(
        &self,
        holder: ObjectSlot,
        kind: &str,
        actor: PlayerId,
    ) -> Result<bool> {
        let object = self.object(holder)?;
        let Ok(cost) = self.printed_face(object)?.cost.play_amount() else {
            return Ok(false);
        };
        let current = self
            .player(seat_name(actor)?)?
            .pp
            .current()
            .unwrap_or_default();
        let in_ex = object.zone == "ex";
        // The probe's card play, rule movement and counters accept only these; the
        // generation, epoch and play clock it advances must not overflow.
        let spell = matches!(kind, "スペル" | "スペル・アドバンス");
        if cost <= current
            || !(matches!(kind, "フォロワー" | "アミュレット")
                || spell
                || (in_ex
                    && matches!(
                        kind,
                        "フォロワー・トークン"
                            | "アミュレット・トークン"
                            | "フォロワー・アドバンス"
                    )))
            || object.state.counters().is_some_and(|counters| {
                !counters.values().all(|count| {
                    count
                        .as_i64()
                        .is_some_and(|count| count >= 0 && (in_ex || count == 0))
                })
            })
            // Moving to Resolution drops the copy. Outside EX it also resets the face and
            // evolution link, but `card_play_permission` has already rejected cards with them.
            || object.copied_characteristics.is_some()
            || object.generation == u64::MAX
            || self.state.ir_epoch.value() == u64::MAX
            || self.state.ir_play_clock.value() == u64::MAX
        {
            return Ok(false);
        }
        if !self.printed_cost_is_final(holder, spell, in_ex)? {
            return Ok(false);
        }
        // The probe checks these first and reports their failure, not the payment's.
        self.check_internal_resources()?;
        Ok(true)
    }

    /// Whether the menu can skip the probe: a follower or amulet in hand whose printed play cost
    /// PP covers, no input of `quote_card_cost` can change it, and the field has room after
    /// payment. `false` leaves the decision to the probe.
    pub(super) fn intrinsic_play_affordable(
        &self,
        holder: ObjectSlot,
        kind: &str,
        actor: PlayerId,
    ) -> Result<bool> {
        let object = self.object(holder)?;
        let Ok(cost) = self.printed_face(object)?.cost.play_amount() else {
            return Ok(false);
        };
        let seat = seat_name(actor)?;
        let current = self.player(seat)?.pp.current().unwrap_or_default();
        // The probe's rule movement from hand accepts only these, and entry needs a free slot.
        if cost > current
            || object.zone != "hand"
            || !matches!(kind, "フォロワー" | "アミュレット")
            || object
                .state
                .counters()
                .is_some_and(|counters| !counters.values().all(|count| count.as_i64() == Some(0)))
            || object.copied_characteristics.is_some()
            || object.generation == u64::MAX
            || self.state.ir_epoch.value() == u64::MAX
            || self.state.ir_play_clock.value() == u64::MAX
            || self.field_full(seat)
        {
            return Ok(false);
        }
        if !self.printed_cost_is_final(holder, false, false)? {
            return Ok(false);
        }
        // The probe checks these first and reports their failure, not the payment's.
        self.check_internal_resources()?;
        Ok(true)
    }

    /// No cost override, keyword, play cost effect, card play cost or field cost declaration can
    /// make `quote_card_cost` differ from the printed cost.
    fn printed_cost_is_final(&self, holder: ObjectSlot, spell: bool, in_ex: bool) -> Result<bool> {
        let object = self.object(holder)?;
        let id = self.slot_id(holder)?;
        if object.state.has_number(ObjectNumber::Cost)
            || self.state.ir_cost.contains_key(id)
            || self.state.ir_keywords.contains_key(id)
            || self
                .card_runtime
                .other_costs
                .iter()
                .any(|effect| effect.kind == CostKind::Play)
            || !self
                .card_runtime
                .definitions
                .cards
                .get(&object.card)
                .is_some_and(|card| {
                    card.card().card_play_costs.is_empty()
                        && (!spell || spell_pays_printed_cost_first(&card.card().abilities))
                })
        {
            return Ok(false);
        }
        for source in self.field_slots() {
            let source = source?;
            // Leaving EX snapshots every field observer, which can fail; the probe reports that.
            if in_ex
                && self
                    .internal_printed_abilities(source)?
                    .iter()
                    .any(|ability| triggers::observes_ex_departure(&ability.node))
            {
                return Ok(false);
            }
            if self.declares_field_cost(source)? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

impl Game {
    pub(in crate::game) fn internal_static_evolution_delta(&self, holder: &str) -> Result<i64> {
        let object = self.object(holder)?;
        if object.zone != "field" {
            return Ok(0);
        }
        if !self.effective_printing_loaded(holder)? {
            return Ok(0);
        }
        let abilities = self
            .internal_printed_abilities(holder)?
            .iter()
            .filter(|ability| {
                static_declarations::contains(&ability.node, Family::Cost)
                    && ability.node.declarations.iter().any(|effect| {
                        matches!(
                            effect,
                            Effect::CostModifier {
                                kind: CostKind::Evolution,
                                ..
                            }
                        )
                    })
            })
            .cloned()
            .collect::<Vec<_>>();
        if abilities.is_empty() {
            return Ok(0);
        }
        let execution = self.provider_execution(holder, None)?;
        let mut total = 0_i64;
        for ability in &abilities {
            for effect in &ability.node.declarations {
                if let Effect::CostModifier {
                    kind: CostKind::Evolution,
                    change: CostChange::Delta { amount },
                    ..
                } = effect
                {
                    check(ability, from_ref(effect))?;
                    total = total
                        .checked_add(execution.integer(self, amount)?.0)
                        .ok_or_else(|| invalid("static evolution delta overflow"))?;
                }
            }
        }
        Ok(total)
    }
}

/// Whether the card's only Spell first pays a fixed PP step, which a card payment quotes.
fn spell_pays_printed_cost_first(abilities: &[Located<Ability>]) -> bool {
    let mut spells = abilities
        .iter()
        .filter(|ability| ability.node.kind == AbilityKind::Spell);
    let (Some(spell), None) = (spells.next(), spells.next()) else {
        return false;
    };
    !super::resource_entry::intrinsic(&spell.node)
        && spell.node.play.as_ref().is_some_and(|play| {
            matches!(&play.costs, CostSpec::Ordered { steps } if steps.first().is_some_and(|step| {
                matches!(step.instruction.action, Action::Resource {
                    player: PlayerRef::Controller {},
                    resource: Resource::PpCurrent,
                    operation: ResourceOperation::Pay,
                    amount: Expr::Literal(_),
                })
            }))
        })
}

fn cost_declaration(ability: &Ability) -> bool {
    static_declarations::contains(ability, Family::Cost)
}
