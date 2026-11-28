use super::super::{
    ChoiceDomain, Comparison, Control, CostSpec, DamageRecipient, Decision, DecisionId,
    DecisionKind, Disjointness, ExecutionRef, InputMode, MemberProjection, Mode, ModeChoiceKind,
    ModeDecision, ModeDecisionKind, ModeId, NatFrozen, NatOperation, ObjectProperty, ObjectReceipt,
    ObjectRef, PaymentOptionality, PaymentTime, PlaySlot, PlaySpec, Predicate, Program, ReceiptId,
    SelectionConstraint, SelectionGroup, SelectionSnapshot, SpellCountTime, Visibility,
};
use super::groups::{Groups, TotalBounds};
use super::{
    AbilitySource, Action, Allocator, BTreeMap, BTreeSet, BatchPolicy, Binding, BodyContext, Bool,
    Cardinality, DamageAmount, DamageFlags, Expr, Int, Located, LoweringError, Nat, Node,
    ObjectView, PlayerRef, PlayerRelation, PlayerSet, RecipientSet, SelectionView, Selector,
    SourceSpan, TextQuantifier, ZoneKind, ast, unsupported,
};
use crate::ir::public_numbers;
use core::slice;

const fn parameter(id: u64, slot: PlaySlot, domain: ChoiceDomain) -> Decision {
    Decision {
        id: DecisionId(id),
        captures: vec![],
        actor: PlayerRef::Controller {},
        domain,
        kind: DecisionKind::PlayParameter {
            slot,
            selection_snapshot: SelectionSnapshot::AtDecision,
            play_scope: ExecutionRef::Current {},
            input: InputMode::Inline,
        },
        visibility: Visibility::Public {},
    }
}

fn check_choice_shape(
    target: &ast::Target,
    resolution: bool,
    path: &str,
) -> Result<bool, LoweringError> {
    if target.from.attacking_own_leader.is_some()
        && (resolution
            || !matches!(target.n, Some(ast::NumericArgument::Literal(1)))
            || !matches!(
                target.from.zone,
                Some(ast::TargetZone::Single(ast::TargetSingleZone::Field))
            )
            || !matches!(target.from.who, Some(ast::Side::Opponent))
            || !matches!(target.from.kind, Some(ast::SearchKind::Follower))
            || target.groups.is_some()
            || target.roles.is_some()
            || target.any_of.is_some())
    {
        return Err(unsupported(path));
    }
    if target.from.not_keyword.is_some()
        && (!matches!(
            target.from.zone,
            Some(ast::TargetZone::Single(ast::TargetSingleZone::Field))
        ) || target.from.observation.is_some()
            || target.from.alias.is_some()
            || target.from.r#where.is_some()
            || target.from.leader.is_some()
            || target.from.leaders.is_some()
            || target.from.leader_or)
    {
        return Err(unsupported(path));
    }
    if target.roles.is_some()
        && (resolution
            || target.from.leader.is_some()
            || target.from.leaders.is_some()
            || target.from.leader_or
            || !matches!(
                target.from.zone,
                Some(ast::TargetZone::Single(ast::TargetSingleZone::Field))
            ))
    {
        return Err(unsupported(path));
    }
    if target.from.boxed.is_some()
        && (resolution
            || !matches!(
                target.from.zone,
                Some(ast::TargetZone::Single(ast::TargetSingleZone::Field))
            ))
    {
        return Err(unsupported(path));
    }
    let dynamic_count = target
        .n
        .as_ref()
        .or(target.upto.as_ref())
        .is_some_and(ast::NumericArgument::is_dynamic);
    if dynamic_count
        && (resolution
            || target.cost_sum_le.is_some()
            || target.from.observation.is_some()
            || target.from.leader.is_some()
            || target.from.leaders.is_some()
            || target.from.leader_or)
    {
        return Err(unsupported(path));
    }
    if target.from.except.is_some() && target.from.observation.is_none() {
        return Err(unsupported(path));
    }
    if matches!(
        target.from.zone,
        Some(ast::TargetZone::Single(ast::TargetSingleZone::Hand))
    ) && (!resolution
        || !matches!(
            target.from.who,
            Some(ast::Side::Controller | ast::Side::Opponent | ast::Side::Bound(_))
        )
        || target.from.other
        || target.from.has_state_filter()
        || target.distinct_by.as_ref().is_some_and(|distinct| {
            // "Any number of cards of different classes" groups private hand cards by their
            // printed class.
            !matches!(distinct, ast::ChoiceDistinct::Class)
        })
        || target.cost_sum_le.is_some()
        || target.from.leader.is_some()
        || target.from.leaders.is_some()
        || target.from.leader_or)
    {
        return Err(unsupported(path));
    }
    Ok(dynamic_count)
}

fn target_zones(zone: &ast::TargetZone) -> Option<Vec<ZoneKind>> {
    match zone {
        ast::TargetZone::Single(single) => Some(vec![match single {
            ast::TargetSingleZone::EvolveDeck => ZoneKind::Evolve,
            ast::TargetSingleZone::Hand => ZoneKind::Hand,
            ast::TargetSingleZone::Field => ZoneKind::Field,
            ast::TargetSingleZone::Ex => ZoneKind::Ex,
            ast::TargetSingleZone::Cemetery => ZoneKind::Cemetery,
            ast::TargetSingleZone::Banish => ZoneKind::Banish,
        }]),
        ast::TargetZone::PublicPair(zones)
            if zones.len() == 2
                && zones.contains(&ast::TargetSingleZone::Field)
                && zones.contains(&ast::TargetSingleZone::Ex) =>
        {
            Some(vec![ZoneKind::Field, ZoneKind::Ex])
        }
        ast::TargetZone::PublicPair(zones)
            if zones.len() == 2
                && zones.contains(&ast::TargetSingleZone::Cemetery)
                && zones.contains(&ast::TargetSingleZone::Banish) =>
        {
            Some(vec![ZoneKind::Cemetery, ZoneKind::Banish])
        }
        ast::TargetZone::PublicPair(_) => None,
    }
}

pub(super) fn trigger_play_spec(
    entry: &ast::Ability,
    body: &ast::Body,
    trigger_choice: bool,
) -> Option<PlaySpec> {
    let triggered = entry.activate.is_none() && entry.spell.is_none();
    (triggered
        && (body.optional_cost.is_some()
            || body.head_cost.is_some()
            || !body.targets.is_empty()
            || trigger_choice))
        .then(|| PlaySpec {
            limit: None,
            captures: vec![],
            parameters: vec![],
            costs: CostSpec::Ordered { steps: vec![] },
        })
}

impl BodyContext<'_> {
    pub(super) fn targets(
        &mut self,
        targets: &[ast::Target],
        choice: bool,
        path: &str,
    ) -> Result<(), LoweringError> {
        let mut names = BTreeSet::new();
        for target in targets {
            if self.definitions.contains_key(&target.bind)
                || (self.x.is_some() && target.bind == "x")
                || !names.insert(&target.bind)
            {
                return Err(unsupported(path));
            }
            match (choice, target.option) {
                (true, Some(option)) => self
                    .mode_targets
                    .entry(option)
                    .or_default()
                    .push(target.clone()),
                (false, None) => self.target(target, path)?,
                _ => return Err(unsupported(path)),
            }
        }
        Ok(())
    }

    fn target(&mut self, target: &ast::Target, path: &str) -> Result<(), LoweringError> {
        let (domain, _) = self.object_choice(target, path, false)?;
        if !target.any
            && target.roles.is_none()
            && target.upto.is_none()
            && matches!(target.n, Some(ast::NumericArgument::Literal(1)))
            && matches!(target.from.kind, Some(ast::SearchKind::Follower))
            && matches!(
                target.from.zone,
                Some(ast::TargetZone::Single(ast::TargetSingleZone::Field))
            )
            && !target.from.leader_or
            && target.from.leader.is_none()
            && target.from.leaders.is_none()
        {
            self.follower_targets.insert(target.bind.clone());
        }
        self.parameters.push(parameter(
            self.card_allocator.id(path)?,
            PlaySlot::Targets,
            domain,
        ));
        Ok(())
    }

    fn public_target_selector(
        &mut self,
        query: &ast::TargetQuery,
        path: &str,
    ) -> Result<Selector, LoweringError> {
        self.narrowed_target_selector(query, None, path)
    }

    /// A formal target group adds its conditions to the query's own, never replacing them.
    fn narrowed_target_selector(
        &mut self,
        query: &ast::TargetQuery,
        group: Option<&ast::FormalTargetGroup>,
        path: &str,
    ) -> Result<Selector, LoweringError> {
        let zones = query
            .zone
            .as_ref()
            .and_then(target_zones)
            .ok_or_else(|| unsupported(path))?;
        if (zones == [ZoneKind::Evolve]
            && (query.face_up != Some(true) || !matches!(query.who, Some(ast::Side::Controller))))
            || (zones != [ZoneKind::Evolve] && query.face_up.is_some())
        {
            return Err(unsupported(path));
        }
        if query.has_state_filter() && zones != [ZoneKind::Field] {
            return Err(unsupported(path));
        }
        let mut sets = Vec::new();
        let (relation, relative_to) =
            self.side_set(query.who.as_ref().ok_or_else(|| unsupported(path))?, path)?;
        for zone in zones {
            let candidate = Binding::new(1, self.card_allocator.scope(path)?);
            sets.push(Selector::Zone {
                players: PlayerSet {
                    relation,
                    relative_to: relative_to.clone(),
                    cardinality: Cardinality {
                        minimum: Nat(0),
                        maximum: None,
                    },
                    text_quantifier: if matches!(query.who, Some(ast::Side::All)) {
                        TextQuantifier::All
                    } else {
                        TextQuantifier::Implicit
                    },
                },
                zone,
                view: SelectionView::Current {},
                binding: candidate,
                predicate: Box::new({
                    let predicate = super::selection::field_filter(
                        &super::selection::ObjectFilter::from(query),
                        candidate,
                    );
                    let predicate = self.numeric_limits(
                        predicate,
                        candidate,
                        query.cost_le.as_ref(),
                        query.orig_cost_le.as_ref(),
                        path,
                    )?;
                    let predicate = if query.not_same_name_as_this {
                        super::search::exclude_holder_name(predicate, candidate)
                    } else {
                        predicate
                    };
                    match group {
                        Some(group) => Expr::Compute(Box::new(Predicate::And {
                            predicates: vec![
                                predicate,
                                super::selection::field_filter(
                                    &super::selection::ObjectFilter {
                                        trait_id: group.r#trait.as_deref(),
                                        not_class: group.not_class.as_deref(),
                                        original_cost: [
                                            group.orig_cost_eq,
                                            group.orig_cost_le,
                                            None,
                                        ],
                                        ..super::selection::ObjectFilter::default()
                                    },
                                    candidate,
                                ),
                            ],
                        })),
                        None => predicate,
                    }
                }),
            });
        }
        let mut selector = if sets.len() == 1 {
            sets.pop().ok_or_else(|| unsupported(path))?
        } else {
            Selector::Union { sets }
        };
        if query.other {
            selector = Selector::Difference {
                input: Box::new(selector),
                except: Box::new(super::numeric::holder()),
            };
        }
        Ok(selector)
    }

    pub(super) fn object_choice(
        &mut self,
        target: &ast::Target,
        path: &str,
        resolution: bool,
    ) -> Result<(ChoiceDomain, Cardinality), LoweringError> {
        if target.groups.is_some() {
            return self.grouped_target_choice(target, path, resolution);
        }
        if let Some(normalized) = leader_or_union(target) {
            return self.object_choice(&normalized, path, resolution);
        }
        let dynamic_count = check_choice_shape(target, resolution, path)?;
        self.check_union_branches(target, resolution, path)?;
        if target
            .from
            .observation
            .as_ref()
            .is_some_and(|name| !self.public_binding(name))
        {
            if target
                .from
                .cost_le
                .as_ref()
                .is_some_and(ast::NumericArgument::is_dynamic)
                || target
                    .from
                    .orig_cost_le
                    .as_ref()
                    .is_some_and(ast::NumericArgument::is_dynamic)
            {
                return Err(unsupported(path));
            }
            return self.observed_object_choice(
                target,
                slice::from_ref(&target.from),
                path,
                resolution,
            );
        }
        if target.from.not_same_name_as_this
            && (target.from.leader.is_some()
                || target.from.leaders.is_some()
                || target.from.leader_or)
        {
            return Err(unsupported(path));
        }
        self.check_cemetery_target(target, path)?;
        let cardinality = target_cardinality(target, path)?;
        if target.from.leader.is_some() || target.from.leaders.is_some() || target.from.leader_or {
            // 「自分のリーダーか自分の場の他のフォロワー」: only the follower half can be other.
            if target.from.other && !target.from.leader_or {
                return Err(unsupported(path));
            }
            return self.recipient_choice(target, cardinality, path);
        }
        if self.recipient_targets.contains_key(&target.bind) {
            return Err(unsupported(path));
        }
        let binding = Binding::new(self.allocator.id(path)?, self.scope);
        if self.definitions.contains_key(&target.bind)
            || self.searches.contains(&target.bind)
            || self.observations.contains_key(&target.bind)
            || self.targets.insert(target.bind.clone(), binding).is_some()
        {
            return Err(unsupported(path));
        }
        self.record_target_zone(target, cardinality);
        if matches!(
            target.from.zone,
            Some(ast::TargetZone::Single(ast::TargetSingleZone::EvolveDeck))
        ) {
            self.flip_targets.insert(target.bind.clone());
        }
        if resolution
            && matches!(
                target.from.zone,
                Some(ast::TargetZone::Single(ast::TargetSingleZone::Hand))
            )
            && cardinality.maximum.is_none_or(|maximum| maximum.0 > 1)
        {
            self.field_entry.multi.insert(target.bind.clone());
        }
        self.remember_evolution_target(target, cardinality, resolution);
        self.remember_transfer_target(target, cardinality, dynamic_count, resolution);
        let selector = self.target_choice_selector(target, path)?;
        Ok((
            ChoiceDomain::Objects {
                constraint: SelectionConstraint {
                    groups: vec![SelectionGroup {
                        selector,
                        cardinality,
                    }],
                    cardinality,
                    distinct_by: target.distinct_by.as_ref().map(distinct_property),
                    disjoint: Disjointness::Disjoint,
                    aggregate_bounds: if dynamic_count {
                        vec![self.dynamic_target_count(target, path)?]
                    } else {
                        original_cost_cap(target, path)?.into_iter().collect()
                    },
                },
                binding,
                target_roles: self.lower_target_roles(target, cardinality, path)?,
            },
            cardinality,
        ))
    }

    /// Each 「AかB」 branch must stand alone as an ordinary public target query.
    fn check_union_branches(
        &self,
        target: &ast::Target,
        resolution: bool,
        path: &str,
    ) -> Result<(), LoweringError> {
        for branch in target.any_of.iter().flatten() {
            if branch.observation.is_some()
                || branch.leader.is_some()
                || branch.leaders.is_some()
                || branch.leader_or
            {
                return Err(unsupported(path));
            }
            let mut alone = target.clone();
            alone.from = branch.clone();
            alone.any_of = None;
            check_choice_shape(&alone, resolution, path)?;
            self.check_cemetery_target(&alone, path)?;
        }
        Ok(())
    }

    fn target_choice_selector(
        &mut self,
        target: &ast::Target,
        path: &str,
    ) -> Result<Selector, LoweringError> {
        if let Some(name) = &target.from.observation {
            let reference = *self.targets.get(name).ok_or_else(|| unsupported(path))?;
            let input = Selector::Bound { reference };
            let candidate =
                Binding::new(self.allocator.id(path)?, self.card_allocator.scope(path)?);
            let predicate = observed_predicate(slice::from_ref(&target.from), candidate)
                .ok_or_else(|| unsupported(path))?;
            return Ok(if predicate == Expr::Literal(Bool(true)) {
                input
            } else {
                Selector::Filter {
                    input: Box::new(input),
                    binding: candidate,
                    predicate: Box::new(predicate),
                }
            });
        }
        self.branches_selector(
            target
                .any_of
                .as_deref()
                .unwrap_or_else(|| slice::from_ref(&target.from)),
            None,
            path,
        )
    }

    /// One complete public target query per branch; several branches form one candidate set.
    fn branches_selector(
        &mut self,
        branches: &[ast::TargetQuery],
        group: Option<&ast::FormalTargetGroup>,
        path: &str,
    ) -> Result<Selector, LoweringError> {
        let mut sets = branches
            .iter()
            .map(|branch| {
                let selector = self.narrowed_target_selector(branch, group, path)?;
                self.target_extremum(branch, selector, path)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(if sets.len() == 1 {
            sets.remove(0)
        } else {
            Selector::Union { sets }
        })
    }

    fn grouped_target_choice(
        &mut self,
        target: &ast::Target,
        path: &str,
        resolution: bool,
    ) -> Result<(ChoiceDomain, Cardinality), LoweringError> {
        let groups = target.groups.as_ref().ok_or_else(|| unsupported(path))?;
        let count = u64::try_from(groups.len()).map_err(|_overflow| unsupported(path))?;
        let cardinality = target_cardinality(target, path)?;
        let required = target.n.is_some();
        if resolution
            || !matches!(count, 2 | 3)
            || cardinality.maximum != Some(Nat(count))
            || (required && (count != 2 || cardinality.minimum != Nat(count)))
            || check_choice_shape(target, false, path)?
            || target.any
            || target.roles.is_some()
            || target.distinct_by.is_some()
            || target.cost_sum_le.is_some()
            || !matches!(target.from.who, Some(ast::Side::Controller))
            || !matches!(target.from.kind, Some(ast::SearchKind::Follower))
            || !matches!(
                target.from.zone,
                Some(ast::TargetZone::Single(
                    ast::TargetSingleZone::Cemetery | ast::TargetSingleZone::Banish
                ))
            )
        {
            return Err(unsupported(path));
        }
        let mut plain = target.clone();
        plain.groups = None;
        let (mut domain, _) = self.object_choice(&plain, path, false)?;
        let branches = target
            .any_of
            .as_deref()
            .unwrap_or_else(|| slice::from_ref(&target.from));
        let mut lowered = Groups::new(TotalBounds::Explicit(cardinality));
        for group in groups {
            if group.orig_cost_eq.is_some() == group.orig_cost_le.is_some() {
                return Err(unsupported(path));
            }
            lowered.push(
                Cardinality {
                    minimum: Nat(u64::from(required)),
                    maximum: Some(Nat(1)),
                },
                || self.branches_selector(branches, Some(group), path),
                path,
            )?;
        }
        let ChoiceDomain::Objects { constraint, .. } = &mut domain else {
            return Err(unsupported(path));
        };
        constraint.groups = lowered.finish(None).groups;
        Ok((domain, cardinality))
    }

    fn lower_target_roles(
        &mut self,
        target: &ast::Target,
        cardinality: Cardinality,
        path: &str,
    ) -> Result<Option<super::super::TargetRoleSpec>, LoweringError> {
        let Some(roles) = &target.roles else {
            return Ok(None);
        };
        if roles.len() != 2
            || roles
                .values()
                .filter(|role| matches!(role, ast::TargetRole::IfNonempty { if_nonempty: 1 }))
                .count()
                != 1
            || roles
                .values()
                .filter(|role| matches!(role, ast::TargetRole::Remaining(_)))
                .count()
                != 1
        {
            return Err(unsupported(path));
        }
        let mut lowered = Vec::new();
        for (index, (name, role)) in roles.iter().enumerate() {
            let binding = Binding::new(self.allocator.id(path)?, self.scope);
            self.target_roles
                .insert((target.bind.clone(), name.clone()), binding);
            // "The first" and "the second": the remainder of at most two objects is a single
            // object too.
            if matches!(role, ast::TargetRole::IfNonempty { if_nonempty: 1 })
                || cardinality.maximum == Some(Nat(2))
            {
                self.single_roles
                    .insert((target.bind.clone(), name.clone()));
            }
            lowered.push(super::super::TargetRole {
                role: Nat(u64::try_from(index).map_err(|_private| unsupported(path))?),
                cardinality: match role {
                    ast::TargetRole::IfNonempty { if_nonempty } => {
                        super::super::RoleCardinality::IfNonempty {
                            count: Nat(*if_nonempty),
                        }
                    }
                    ast::TargetRole::Remaining(_) => super::super::RoleCardinality::Remainder {},
                },
                binding,
            });
        }
        Ok(Some(super::super::TargetRoleSpec { roles: lowered }))
    }

    fn record_target_zone(&mut self, target: &ast::Target, cardinality: Cardinality) {
        if target
            .from
            .zone
            .as_ref()
            .and_then(target_zones)
            .is_some_and(|zones| {
                matches!(
                    zones.as_slice(),
                    [ZoneKind::Cemetery] | [ZoneKind::Cemetery, ZoneKind::Banish]
                )
            })
            && matches!(target.from.who, None | Some(ast::Side::Controller))
        {
            self.deck_return_targets.insert(target.bind.clone());
        }
        if ability_holder_target(target, cardinality) {
            self.ability_holders.insert(target.bind.clone());
        }
        let public = |query: &ast::TargetQuery| {
            query
                .zone
                .as_ref()
                .and_then(target_zones)
                .is_some_and(|zones| {
                    zones
                        .iter()
                        .all(|zone| matches!(zone, ZoneKind::Field | ZoneKind::Ex))
                })
        };
        if cardinality.maximum == Some(Nat(1))
            && target
                .any_of
                .as_deref()
                .unwrap_or_else(|| slice::from_ref(&target.from))
                .iter()
                .all(public)
        {
            self.single_targets.insert(target.bind.clone());
        }
        // Cemetery targets lend printed attack and cost, without exposing effective board stats.
        if cardinality.maximum == Some(Nat(1))
            && target.any_of.is_none()
            && matches!(
                &target.from.zone,
                Some(ast::TargetZone::Single(ast::TargetSingleZone::Cemetery))
            )
        {
            self.cemetery_targets.insert(target.bind.clone());
        }
        match &target.from.zone {
            Some(ast::TargetZone::Single(ast::TargetSingleZone::Cemetery))
                if cardinality.maximum == Some(Nat(1)) =>
            {
                self.playable_targets.insert(target.bind.clone());
                if target.any_of.is_none()
                    && target.from.observation.is_none()
                    && matches!(target.from.who, Some(ast::Side::Controller))
                    && cardinality.minimum == Nat(1)
                {
                    self.cemetery_banish_targets.insert(target.bind.clone());
                }
                if matches!(target.from.who, Some(ast::Side::Opponent)) {
                    self.opponent_cemetery_targets.insert(target.bind.clone());
                }
            }
            Some(ast::TargetZone::Single(ast::TargetSingleZone::Ex)) => {
                self.ex_targets.insert(target.bind.clone());
            }
            Some(ast::TargetZone::Single(ast::TargetSingleZone::Hand)) => {
                self.hand_targets.insert(target.bind.clone());
            }
            _ => {}
        }
    }

    fn check_cemetery_target(&self, target: &ast::Target, path: &str) -> Result<(), LoweringError> {
        // Only the controller's own banish zone is selected by printed cards.
        if target
            .from
            .zone
            .as_ref()
            .and_then(target_zones)
            .is_some_and(|zones| zones.contains(&ZoneKind::Banish))
            && (target.from.leader_or || !matches!(target.from.who, Some(ast::Side::Controller)))
        {
            return Err(unsupported(path));
        }
        if matches!(
            target.from.zone,
            Some(ast::TargetZone::Single(ast::TargetSingleZone::Cemetery))
        ) && (target.from.leader_or
            || !(matches!(
                target.from.who,
                Some(ast::Side::Controller | ast::Side::Opponent)
            ) || matches!((&target.from.who, &self.holder_choice),
                (Some(ast::Side::Bound(holder)), Some(chooser)) if holder == chooser)))
        {
            return Err(unsupported(path));
        }
        if matches!(
            target.from.zone,
            Some(ast::TargetZone::Single(ast::TargetSingleZone::Cemetery))
        ) && matches!(target.from.who, Some(ast::Side::Opponent))
            && (!self.nested_targets.contains(&target.bind)
                || target_cardinality(target, path)?.maximum != Some(Nat(1)))
        {
            return Err(unsupported(path));
        }
        Ok(())
    }

    fn dynamic_target_count(
        &mut self,
        target: &ast::Target,
        path: &str,
    ) -> Result<super::super::AggregateBound, LoweringError> {
        let Some(ast::NumericArgument::Expression(argument)) =
            target.n.as_ref().or(target.upto.as_ref())
        else {
            return Err(unsupported(path));
        };
        let number: ast::Number = super::decode(argument.as_ref().clone(), path)?;
        let value = if let (
            ast::Number::CountOf {
                count_of: ast::CountOf::Named(name),
            },
            Some((declared, reference)),
        ) = (&number, &self.declared_material)
            && target.upto.is_some()
            && name == declared
        {
            super::numeric::aggregate_count(
                Selector::Bound {
                    reference: *reference,
                },
                None,
            )
        } else {
            self.number(&number, path, &mut BTreeSet::new())?
        };
        let comparison = if target.n.is_some() {
            Comparison::Equal
        } else {
            Comparison::LessEqual
        };
        if !public_numbers::target_count(&value, comparison) {
            return Err(unsupported(path));
        }
        Ok(super::super::AggregateBound {
            property: super::super::NumericProperty::Count,
            comparison,
            value,
        })
    }

    /// Branches share the chooser's hand authority; overlapping candidates are offered once.
    pub(super) fn hand_union_choice(
        &mut self,
        target: &ast::Target,
        branches: &[ast::TargetQuery],
        path: &str,
    ) -> Result<(ChoiceDomain, Cardinality), LoweringError> {
        if check_choice_shape(target, true, path)?
            || target.distinct_by.is_some()
            || target.cost_sum_le.is_some()
            || branches.iter().any(|branch| {
                branch.except.is_some()
                    || branch.alias.is_some()
                    || branch.r#where.is_some()
                    || branch.leader.is_some()
                    || branch.leaders.is_some()
                    || branch.leader_or
                    || branch.other
                    || branch.not_same_name_as_this
                    || branch.has_evolve.is_some()
                    || branch.face_up.is_some()
                    || branch.has_state_filter()
                    || branch.hp_le.is_some()
                    || branch.power_le.is_some()
                    || branch.power_ge.is_some()
                    || branch
                        .cost_le
                        .as_ref()
                        .is_some_and(ast::NumericArgument::is_dynamic)
                    || branch
                        .orig_cost_le
                        .as_ref()
                        .is_some_and(ast::NumericArgument::is_dynamic)
            })
            || self.recipient_targets.contains_key(&target.bind)
        {
            return Err(unsupported(path));
        }
        let cardinality = target_cardinality(target, path)?;
        let binding = Binding::new(self.allocator.id(path)?, self.scope);
        if self.definitions.contains_key(&target.bind)
            || self.searches.contains(&target.bind)
            || self.observations.contains_key(&target.bind)
            || self.targets.insert(target.bind.clone(), binding).is_some()
        {
            return Err(unsupported(path));
        }
        self.record_target_zone(target, cardinality);
        if cardinality.maximum.is_none_or(|maximum| maximum.0 > 1) {
            self.field_entry.multi.insert(target.bind.clone());
        }
        let sets = branches
            .iter()
            .map(|branch| self.public_target_selector(branch, path))
            .collect::<Result<Vec<_>, _>>()?;
        Ok((
            ChoiceDomain::Objects {
                constraint: SelectionConstraint {
                    groups: vec![SelectionGroup {
                        selector: Selector::Union { sets },
                        cardinality,
                    }],
                    cardinality,
                    distinct_by: None::<ObjectProperty>,
                    disjoint: Disjointness::Disjoint,
                    aggregate_bounds: vec![],
                },
                binding,
                target_roles: None,
            },
            cardinality,
        ))
    }

    /// Each branch filters the same Look receipt; several branches form one OR candidate set.
    pub(super) fn observed_object_choice(
        &mut self,
        target: &ast::Target,
        branches: &[ast::TargetQuery],
        path: &str,
        resolution: bool,
    ) -> Result<(ChoiceDomain, Cardinality), LoweringError> {
        let observation = target
            .from
            .observation
            .as_ref()
            .ok_or_else(|| unsupported(path))?;
        if !resolution
            || (branches.len() != 1 && branches.iter().any(|branch| branch.except.is_some()))
            || branches.iter().any(|branch| {
                branch.observation.as_ref() != Some(observation)
                    || branch.alias.is_some()
                    || branch.r#where.is_some()
                    || branch.who.is_some()
                    || branch.zone.is_some()
                    || branch.leader.is_some()
                    || branch.leaders.is_some()
                    || branch.leader_or
                    || branch.other
                    || branch.has_evolve.is_some()
                    || branch.face_up.is_some()
                    || branch.has_state_filter()
                    || branch.hp_le.is_some()
                    || branch.power_le.is_some()
                    || branch.power_ge.is_some()
            })
            || (target.distinct_by.is_some() && target.cost_sum_le.is_some())
            || self.recipient_targets.contains_key(&target.bind)
            || self.targets.contains_key(&target.bind)
            || self.definitions.contains_key(&target.bind)
            || self.searches.contains(&target.bind)
        {
            return Err(unsupported(path));
        }
        let receipt = self
            .observations
            .get(observation)
            .filter(|receipt| {
                matches!(
                    receipt,
                    ObjectReceipt::Look { .. } | ObjectReceipt::Reveal { .. }
                )
            })
            .ok_or_else(|| unsupported(path))?
            .clone();
        let cardinality = match (
            target.n.as_ref().and_then(ast::NumericArgument::literal),
            target.upto.as_ref().and_then(ast::NumericArgument::literal),
            target.any,
        ) {
            (Some(count), None, false) => Cardinality {
                minimum: Nat(count),
                maximum: Some(Nat(count)),
            },
            (None, Some(count), false) => Cardinality {
                minimum: Nat(0),
                maximum: Some(Nat(count)),
            },
            _ => return Err(unsupported(path)),
        };
        let binding = Binding::new(self.allocator.id(path)?, self.scope);
        if self.observations.contains_key(&target.bind)
            || self.targets.insert(target.bind.clone(), binding).is_some()
        {
            return Err(unsupported(path));
        }
        self.observed_targets.insert(target.bind.clone());
        if cardinality.maximum.is_none_or(|maximum| maximum.0 > 1) {
            self.field_entry.multi.insert(target.bind.clone());
        }
        let candidate = Binding::new(1, self.card_allocator.scope(path)?);
        let predicate = observed_predicate(branches, candidate).ok_or_else(|| unsupported(path))?;
        let selector = Selector::Filter {
            input: Box::new(Selector::ReceiptMembers {
                receipt,
                projection: MemberProjection::Before,
            }),
            binding: candidate,
            predicate: Box::new(predicate),
        };
        Ok((
            ChoiceDomain::Objects {
                constraint: SelectionConstraint {
                    groups: vec![SelectionGroup {
                        selector,
                        cardinality,
                    }],
                    cardinality,
                    distinct_by: target.distinct_by.as_ref().map(distinct_property),
                    disjoint: Disjointness::Disjoint,
                    aggregate_bounds: original_cost_cap(target, path)?.into_iter().collect(),
                },
                binding,
                target_roles: None,
            },
            cardinality,
        ))
    }

    fn recipient_choice(
        &mut self,
        target: &ast::Target,
        cardinality: Cardinality,
        path: &str,
    ) -> Result<(ChoiceDomain, Cardinality), LoweringError> {
        if target.distinct_by.is_some()
            || target.cost_sum_le.is_some()
            || target.from.keyword.is_some()
            || !target.from.traits_all.is_empty()
            || target.from.traits_any.is_some()
            || target.from.token.is_some()
            || !target.from.names.is_empty()
            || target.from.has_evolve.is_some()
            || target.from.has_state_filter()
            || target.from.face_up.is_some()
            || target.from.has_numeric_filter()
            || target.from.class.is_some()
            || target.from.not_class.is_some()
            || self.recipient_targets.contains_key(&target.bind)
            || self.targets.contains_key(&target.bind)
            || self.definitions.contains_key(&target.bind)
            || self.searches.contains(&target.bind)
            || self.observations.contains_key(&target.bind)
        {
            return Err(unsupported(path));
        }
        let players = recipient_players(&target.from, path)?;
        let leaders = RecipientSet::Leaders {
            players: players.clone(),
        };
        let candidates = if target.from.leader_or {
            let candidate = Binding::new(1, self.card_allocator.scope(path)?);
            let mut followers = Selector::Zone {
                players,
                zone: ZoneKind::Field,
                view: SelectionView::Current {},
                binding: candidate,
                // The same filter an ordinary field target applies, so names are kept too.
                predicate: Box::new(super::selection::field_filter(
                    &super::selection::ObjectFilter::from(&target.from),
                    candidate,
                )),
            };
            if target.from.other {
                followers = Selector::Difference {
                    input: Box::new(followers),
                    except: Box::new(super::numeric::holder()),
                };
            }
            RecipientSet::Union {
                sets: vec![leaders, RecipientSet::Objects { objects: followers }],
            }
        } else if target.from.r#trait.is_some() {
            return Err(unsupported(path));
        } else {
            leaders
        };
        let binding = Binding::new(self.allocator.id(path)?, self.scope);
        self.recipient_targets.insert(target.bind.clone(), binding);
        Ok((
            ChoiceDomain::Recipients {
                candidates,
                cardinality,
                binding,
            },
            cardinality,
        ))
    }

    pub(super) fn recipients(
        &mut self,
        recipients: &ast::Recipients,
        path: &str,
    ) -> Result<RecipientSet, LoweringError> {
        Ok(match recipients {
            ast::Recipients::Target(name) if name == "this" => RecipientSet::Objects {
                objects: super::numeric::holder(),
            },
            ast::Recipients::Role { role } => RecipientSet::Objects {
                objects: Selector::Bound {
                    reference: *self
                        .target_roles
                        .get(&(role.of.clone(), role.name.clone()))
                        .ok_or_else(|| unsupported(path))?,
                },
            },
            ast::Recipients::Field(query) => RecipientSet::Objects {
                objects: self.objects(&ast::Objects::Zone(query.clone()), path)?,
            },
            ast::Recipients::Leader { leader } => RecipientSet::Explicit {
                recipients: vec![DamageRecipient::Leader {
                    player: match leader {
                        ast::LeaderSide::Controller => PlayerRef::Controller {},
                        ast::LeaderSide::Opponent => super::super::events::timing::opponent(),
                    },
                }],
            },
            ast::Recipients::ProcedureLeader { leader } => RecipientSet::Explicit {
                recipients: vec![DamageRecipient::Leader {
                    player: self.named_player(leader, path)?,
                }],
            },
            ast::Recipients::Leaders { leaders } => RecipientSet::Leaders {
                players: PlayerSet {
                    relation: match leaders {
                        ast::LeaderGroup::All => PlayerRelation::All,
                        ast::LeaderGroup::Opponents => PlayerRelation::Opponents,
                    },
                    relative_to: PlayerRef::Controller {},
                    cardinality: Cardinality {
                        minimum: Nat(0),
                        maximum: None,
                    },
                    text_quantifier: TextQuantifier::All,
                },
            },
            ast::Recipients::Target(name) if self.recipient_targets.contains_key(name) => {
                RecipientSet::Bound {
                    recipients: *self
                        .recipient_targets
                        .get(name)
                        .ok_or_else(|| unsupported(path))?,
                }
            }
            ast::Recipients::LeaderOf { leader_of } => RecipientSet::Explicit {
                recipients: vec![DamageRecipient::Leader {
                    player: self.selected_player(
                        leader_of,
                        super::super::Role::Controller,
                        path,
                    )?,
                }],
            },
            ast::Recipients::Target(name) => RecipientSet::Objects {
                objects: if let Some(reference) = self.targets.get(name) {
                    Selector::Bound {
                        reference: *reference,
                    }
                } else if name == "attack_target" {
                    self.attack_target_objects(path)?
                } else if name == "it" {
                    self.objects(&ast::Objects::Bound(name.clone()), path)?
                } else {
                    return Err(unsupported(path));
                },
            },
            ast::Recipients::Union { any_of } => self.recipient_union(any_of, path)?,
        })
    }

    pub(super) fn damage(
        &mut self,
        damage: &ast::Damage,
        path: &str,
    ) -> Result<Action, LoweringError> {
        let recipients = self.recipients(&damage.to, path)?;
        let mut value = match (&damage.n, &self.declared_material) {
            (
                ast::Number::CountOf {
                    count_of: ast::CountOf::Named(name),
                },
                Some((declared, reference)),
            ) if damage.distribute == Some(true) && name == declared => {
                super::numeric::aggregate_count(
                    Selector::Bound {
                        reference: *reference,
                    },
                    None,
                )
            }
            _ => self.number(&damage.n, path, &mut BTreeSet::new())?,
        };
        if let Some(replacements) = &damage.instead {
            let [replacement] = replacements.as_slice() else {
                return Err(unsupported(path));
            };
            value = Expr::Compute(Box::new(super::IntOperation::Conditional {
                condition: self.condition(&replacement.r#if, path)?,
                then_value: self.number(&replacement.n, path, &mut BTreeSet::new())?,
                else_value: value,
            }));
        }
        let amount = if damage.distribute == Some(true) {
            let declaration_scope = self.parameters.iter().find_map(|parameter| {
                match (&recipients, &parameter.domain) {
                    (
                        RecipientSet::Objects {
                            objects: Selector::Bound { reference },
                        },
                        ChoiceDomain::Objects { binding, .. },
                    ) if reference == binding => Some(binding.key().0),
                    (
                        RecipientSet::Bound { recipients },
                        ChoiceDomain::Recipients { binding, .. },
                    ) if recipients == binding => Some(binding.key().0),
                    _ => None,
                }
            });
            let scope = declaration_scope
                .filter(|_| self.formal_play)
                .ok_or_else(|| unsupported(path))?;
            let total = if let Expr::Compute(operation) = &value
                && let super::IntOperation::FromNat { value: natural } = operation.as_ref()
                && public_numbers::material_count(natural).is_some()
            {
                natural.clone()
            } else if let Expr::Literal(Int(total)) = value {
                Expr::Literal(Nat(
                    u64::try_from(total).map_err(|_private| unsupported(path))?
                ))
            } else {
                Expr::Compute(Box::new(NatOperation::CheckedInt { value }))
            };
            let binding = Binding::new(self.allocator.id(path)?, scope);
            self.parameters.push(parameter(
                self.card_allocator.id(path)?,
                PlaySlot::Distribution,
                ChoiceDomain::Distribution {
                    recipients: recipients.clone(),
                    total,
                    minimum: Nat(1),
                    binding,
                },
            ));
            DamageAmount::Allocation { binding }
        } else {
            if damage.distribute_at.is_some() {
                return Err(unsupported(path));
            }
            DamageAmount::Uniform { amount: value }
        };
        Ok(Action::Damage {
            recipients,
            amount,
            flags: DamageFlags::Ability,
            source: ObjectView::SourceInformation {},
            batch: BatchPolicy::Instruction {},
        })
    }

    fn numeric_mode_limit(
        &mut self,
        argument: &super::Value,
        path: &str,
    ) -> Result<Expr<Nat>, LoweringError> {
        let number: ast::Number = super::decode(argument.clone(), path)?;
        match (&number, &self.declared_material) {
            (
                ast::Number::CountOf {
                    count_of: ast::CountOf::Named(name),
                },
                Some((declared, reference)),
            ) if name == declared => Ok(Expr::Live(Box::new(super::NatRead::ZoneCount {
                selector: Selector::Bound {
                    reference: *reference,
                },
            }))),
            (ast::Number::Per { per }, _)
                if per.unit > 0 && matches!(per.of, ast::Number::Count { .. }) =>
            {
                let value = self.number(&number, path, &mut BTreeSet::new())?;
                if !public_numbers::check(&value) {
                    return Err(unsupported(path));
                }
                Ok(Expr::Compute(Box::new(NatOperation::CheckedInt { value })))
            }
            _ => Err(unsupported(path)),
        }
    }

    pub(super) fn choice(
        &mut self,
        choice: &ast::Choice,
        path: &str,
        source: &SourceSpan,
        ability_source: &AbilitySource,
    ) -> Result<Located<Node>, LoweringError> {
        if self.choice_context == super::ChoiceContext::Mode
            || !self.formal_play
            || choice.options.is_empty()
        {
            return Err(unsupported(path));
        }
        let maximum = u64::try_from(choice.options.len()).map_err(|_private| unsupported(path))?;
        let (count, cardinality) = if let Some(ast::ModeCap::Count { count }) = &choice.upto {
            if choice.n.is_some() || choice.instead.is_some() || choice.exclude_chosen.is_some() {
                return Err(unsupported(path));
            }
            #[expect(
                clippy::unneeded_field_pattern,
                reason = "New count filters must require an explicit admission decision."
            )]
            let ast::CountQuery {
                acted: None,
                face_up: None,
                class: None,
                not_class: None,
                other: false,
                who: ast::Side::Controller,
                zone: ast::CountZone::Field,
                kind: None,
                keyword: None,
                r#trait: Some(_),
                traits_any: None,
                name: _,
                names: _,
                name_contains: None,
                orig_cost_eq: None,
                orig_cost_ge: None,
                token: None,
                not_token: None,
            } = count.as_ref()
            else {
                return Err(unsupported(path));
            };
            let count_expression = self.zone_count(count, path)?;
            let Expr::Compute(operation) = count_expression else {
                return Err(unsupported(path));
            };
            let super::super::IntOperation::FromNat { value } = *operation else {
                return Err(unsupported(path));
            };
            (
                value,
                Cardinality {
                    minimum: Nat(1),
                    maximum: None,
                },
            )
        } else if let Some(ast::ModeCap::Number(argument)) = &choice.upto {
            if choice.n.is_some() || choice.instead.is_some() || choice.exclude_chosen.is_some() {
                return Err(unsupported(path));
            }
            (
                self.numeric_mode_limit(argument, path)?,
                Cardinality {
                    minimum: Nat(1),
                    maximum: None,
                },
            )
        } else {
            choice_count(self, choice, maximum, path)?
        };
        if choice.exclude_chosen.is_some()
            && (choice.n != Some(1) || choice.upto.is_some() || choice.instead.is_some())
        {
            return Err(unsupported(path));
        }
        if self.mode_targets.keys().any(|id| *id == 0 || *id > maximum) {
            return Err(unsupported(path));
        }
        self.modes(
            ModeShape {
                options: &choice.options,
                count,
                cardinality,
                exclude: choice.exclude_chosen.is_some(),
                kind: ModeChoiceKind::ChoiceKeyword,
                actor: PlayerRef::Controller {},
            },
            path,
            source,
            ability_source,
        )
    }

    pub(super) fn either(
        &mut self,
        either: &ast::Either,
        path: &str,
        source: &SourceSpan,
        ability_source: &AbilitySource,
    ) -> Result<Located<Node>, LoweringError> {
        if either.options.len() < 2 || either.bind.is_some() {
            return Err(unsupported(path));
        }
        self.modes(
            ModeShape {
                options: &either.options,
                count: Expr::Literal(Nat(1)),
                cardinality: Cardinality {
                    minimum: Nat(1),
                    maximum: Some(Nat(1)),
                },
                exclude: false,
                kind: ModeChoiceKind::ResolutionAlternative,
                actor: match either.who {
                    None | Some(ast::LeaderSide::Controller) => PlayerRef::Controller {},
                    Some(ast::LeaderSide::Opponent) => super::super::events::timing::opponent(),
                },
            },
            path,
            source,
            ability_source,
        )
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Mode-local contexts preserve the complete binding environment at one boundary."
    )]
    fn modes(
        &mut self,
        shape: ModeShape<'_>,
        path: &str,
        source: &SourceSpan,
        ability_source: &AbilitySource,
    ) -> Result<Located<Node>, LoweringError> {
        let resolution = shape.kind == ModeChoiceKind::ResolutionAlternative;
        let mut modes = Vec::new();
        for (index, steps) in shape.options.iter().enumerate() {
            let mode_id = index.checked_add(1).ok_or_else(|| unsupported(path))?;
            let mode_id = u64::try_from(mode_id).map_err(|_error| unsupported(path))?;
            let scope = self.card_allocator.scope(path)?;
            let mut context = BodyContext {
                declared_names: self.declared_names.clone(),
                declared_numbers: self.declared_numbers.clone(),
                x: None,
                declared_material: None,
                discard_event: self.discard_event,
                banish_event: self.banish_event,
                hand_exit: self.hand_exit,
                static_zone: self.static_zone,
                source_stats: self.source_stats,
                activation_zone: self.activation_zone,
                subject_event: self.subject_event,
                damage_event: self.damage_event,
                dice_event: self.dice_event,
                dice_results: self.dice_results.clone(),
                equip_event: self.equip_event,
                drive_checked_event: self.drive_checked_event,
                source_use: self.source_use,
                counter_read_view: self.counter_read_view,
                players: self.players.clone(),
                kind_followers: self.kind_followers.clone(),
                procedure_player: self.procedure_player,
                look_viewers: self.look_viewers.clone(),
                leave_event: self.leave_event,
                entry_event: self.entry_event,
                evolution: None,
                source_can_enter_field: self.source_can_enter_field,
                spell: self.spell,
                departure_to_cemetery: self.departure_to_cemetery,
                departed_subject: self.departed_subject,
                scope,
                definition: self.definition,
                payment_result: None,
                local_payments: self.local_payments.clone(),
                allocator: Allocator {
                    next: self.allocator.next,
                    ..Allocator::default()
                },
                card_allocator: self.card_allocator,
                definitions: self.definitions,
                searches: BTreeSet::new(),
                ex_outputs: BTreeMap::new(),
                field_outputs: BTreeMap::new(),
                evolution_targets: BTreeMap::new(),
                transfer_targets: BTreeSet::new(),
                ex_targets: BTreeSet::new(),
                flip_targets: BTreeSet::new(),
                hand_targets: BTreeSet::new(),
                playable_targets: BTreeSet::new(),
                opponent_cemetery_targets: BTreeSet::new(),
                cemetery_banish_targets: BTreeSet::new(),
                deck_return_targets: BTreeSet::new(),
                nested_targets: super::nested_targets(steps),
                observations: BTreeMap::new(),
                receipt_reads: super::ReceiptReads::default(),
                observed_targets: BTreeSet::new(),
                field_entry: super::FieldEntryGuard::default(),
                targets: BTreeMap::new(),
                follower_targets: BTreeSet::new(),
                target_roles: BTreeMap::new(),
                single_roles: BTreeSet::new(),
                ability_holders: BTreeSet::new(),
                single_targets: BTreeSet::new(),
                cemetery_targets: BTreeSet::new(),
                holder_choice: None,
                recipient_targets: BTreeMap::new(),
                parameters: vec![],
                resolution_scope: self.resolution_scope,
                public_reveal_scope: self.resolution_scope,
                branch_reveals: vec![],
                resolution_captures: vec![],
                event_captures: vec![],
                event_trigger: None,
                formal_play: !resolution,
                choice_context: super::ChoiceContext::Mode,
                auto: None,
                mode_targets: BTreeMap::new(),
            };
            if resolution {
                context.payment_result.clone_from(&self.payment_result);
                context.searches.clone_from(&self.searches);
                context.ex_outputs.clone_from(&self.ex_outputs);
                context.field_outputs.clone_from(&self.field_outputs);
                context
                    .evolution_targets
                    .clone_from(&self.evolution_targets);
                context.ex_targets.clone_from(&self.ex_targets);
                context.flip_targets.clone_from(&self.flip_targets);
                context.hand_targets.clone_from(&self.hand_targets);
                context.playable_targets.clone_from(&self.playable_targets);
                context
                    .opponent_cemetery_targets
                    .clone_from(&self.opponent_cemetery_targets);
                context
                    .cemetery_banish_targets
                    .clone_from(&self.cemetery_banish_targets);
                context
                    .deck_return_targets
                    .clone_from(&self.deck_return_targets);
                context.observations.clone_from(&self.observations);
                context.receipt_reads.clone_from(&self.receipt_reads);
                context.observed_targets.clone_from(&self.observed_targets);
                context.field_entry.multi = self.field_entry.multi.clone();
                context
                    .field_entry
                    .holders
                    .clone_from(&self.field_entry.holders);
                context.targets.clone_from(&self.targets);
                context.follower_targets.clone_from(&self.follower_targets);
                context.target_roles.clone_from(&self.target_roles);
                context.single_roles.clone_from(&self.single_roles);
                context.ability_holders.clone_from(&self.ability_holders);
                context.single_targets.clone_from(&self.single_targets);
                context.cemetery_targets.clone_from(&self.cemetery_targets);
                context
                    .recipient_targets
                    .clone_from(&self.recipient_targets);
            }
            if !resolution && let Some(targets) = self.mode_targets.get(&mode_id) {
                for target in targets {
                    context.target(target, path)?;
                }
            }
            let head = if resolution { "either" } else { "choice" };
            let (body, costs) = mode_body(
                &mut context,
                steps,
                resolution,
                source,
                ability_source,
                &format!("{path}/{head}/options/{index}"),
            )?;
            self.allocator.next = context.allocator.next;
            self.resolution_captures
                .append(&mut context.resolution_captures);
            context.parameters.sort_by_key(|parameter| {
                matches!(
                    parameter.kind,
                    DecisionKind::PlayParameter {
                        slot: PlaySlot::CostMaterials,
                        ..
                    }
                )
            });
            modes.push(Mode {
                costs,
                id: ModeId(mode_id),
                parameters: context.parameters,
                body,
            });
        }
        let id = self.card_allocator.id(path)?;
        let chosen = shape.decision(
            id,
            Binding::new(self.allocator.id(path)?, self.scope),
            &modes,
        );
        let mut source = source.clone();
        path.clone_into(&mut source.author_path);
        Ok(Located {
            source,
            node: Node::Control {
                control: Control::Mode {
                    modes,
                    count: shape.count,
                    chosen,
                    choice_kind: shape.kind,
                },
            },
        })
    }
}

fn mode_body(
    context: &mut BodyContext<'_>,
    steps: &[ast::Step],
    resolution: bool,
    source: &SourceSpan,
    origin: &AbilitySource,
    path: &str,
) -> Result<(Program, CostSpec), LoweringError> {
    let [ast::Step::Pay(payment)] = steps else {
        return Ok((
            context.steps(steps, path, source, origin)?,
            CostSpec::Ordered { steps: vec![] },
        ));
    };
    // A chosen mode is paid by its chooser and has no separate payment result.
    if resolution
        || !matches!(
            payment.who,
            None | Some(ast::Participant::Side(ast::LeaderSide::Controller))
        )
        || payment.result.is_some()
    {
        return Err(unsupported(path));
    }
    if super::x_pp::uses_pp_x(&payment.cost) {
        context.declare_x(path)?;
        let paid = super::payment::lower(context, &payment.cost, origin, path)?;
        context.parameters.extend(paid.parameters);
        context.check_x(path)?;
        return Ok((
            context.steps(&payment.steps, path, source, origin)?,
            paid.costs,
        ));
    }
    let paid = super::payment::lower(context, &payment.cost, origin, path)?;
    context.parameters.extend(paid.parameters);
    let scope = context.scope;
    context.scope = context.card_allocator.scope(path)?;
    let body = context.steps(&payment.steps, path, source, origin)?;
    context.scope = scope;
    let receipt = ReceiptId(context.card_allocator.id(path)?);
    Ok((
        Program {
            scope,
            steps: vec![BodyContext::located_step(
                source,
                path,
                Node::Control {
                    control: Control::Pay {
                        at: PaymentTime::PlayParameter,
                        costs: paid.costs,
                        optional: PaymentOptionality::Optional,
                        on_paid: body,
                        receipt,
                    },
                },
            )],
        },
        CostSpec::Ordered { steps: vec![] },
    ))
}

struct ModeShape<'options> {
    options: &'options [Vec<ast::Step>],
    count: Expr<Nat>,
    cardinality: Cardinality,
    exclude: bool,
    kind: ModeChoiceKind,
    actor: PlayerRef,
}

impl ModeShape<'_> {
    fn decision(&self, id: u64, binding: Binding<Vec<ModeId>>, modes: &[Mode]) -> ModeDecision {
        ModeDecision {
            id: DecisionId(id),
            actor: self.actor.clone(),
            domain: ChoiceDomain::Modes {
                modes: modes.iter().map(|mode| mode.id).collect(),
                cardinality: self.cardinality,
                binding,
                exclude_used: self
                    .exclude
                    .then_some(super::super::ModeExclusion::CurrentTurnAbilityInstance),
            },
            kind: if self.kind == ModeChoiceKind::ResolutionAlternative {
                ModeDecisionKind::ResolutionChoice {
                    cardinality: self.cardinality,
                }
            } else {
                ModeDecisionKind::PlayParameter {
                    play_scope: ExecutionRef::Current {},
                    input: InputMode::Inline,
                }
            },
            visibility: Visibility::Public {},
        }
    }
}

fn choice_count(
    context: &mut BodyContext<'_>,
    choice: &ast::Choice,
    printed: u64,
    path: &str,
) -> Result<(Expr<Nat>, Cardinality), LoweringError> {
    let upto = match &choice.upto {
        None => None,
        Some(ast::ModeCap::Fixed(number)) => Some(*number),
        Some(ast::ModeCap::Count { .. } | ast::ModeCap::Number(_)) => {
            return Err(unsupported(path));
        }
    };
    let (number, exact) = quantity(choice.n, upto, path)?;
    let cap = number.min(printed);
    let bounds = Cardinality {
        minimum: Nat(if exact { cap } else { u64::from(cap > 0) }),
        maximum: Some(Nat(cap)),
    };
    let Some(replacements) = &choice.instead else {
        return Ok((Expr::Literal(Nat(number)), bounds));
    };
    // Multiple matching replacements require an independently specified precedence.
    let [replacement] = replacements.as_slice() else {
        return Err(unsupported(path));
    };
    let (changed, changed_exact) = quantity(replacement.n, replacement.upto, path)?;
    if (exact && number != 1) || (changed_exact && changed != 1) {
        return Err(unsupported(path));
    }
    let at_least = |read, threshold| {
        Expr::Compute(Box::new(Predicate::CompareNat {
            left: Expr::Frozen(Box::new(read)),
            comparison: Comparison::GreaterEqual,
            right: Expr::Literal(Nat(threshold)),
        }))
    };
    let condition = match &replacement.r#if {
        ast::ModeCondition::Cmp(comparison) => context.public_mode_condition(comparison, path)?,
        ast::ModeCondition::History(history) => context.history_condition(history, path)?,
        // The play declaration precedes the modes; a failed payment reverts the whole play.
        ast::ModeCondition::Paid(paid) => context.paid_condition(paid, path)?,
        ast::ModeCondition::EnteredFrom(origin)
            if matches!(origin.zone, ast::EntryOriginZone::Cemetery) =>
        {
            context.entered_from(origin, path)?
        }
        ast::ModeCondition::EnteredFrom(_) => return Err(unsupported(path)),
        ast::ModeCondition::EnteredBy(condition) => context.entered_by(condition, path)?,
        ast::ModeCondition::LeaderClass(class) => super::conditions::leader_class(class),
        ast::ModeCondition::LeaderLife(threshold) => Expr::Compute(Box::new(
            super::conditions::leader_life_condition(threshold, path)?,
        )),
        ast::ModeCondition::Spellchain(threshold) => at_least(
            NatFrozen::SpellChain {
                player: PlayerRef::Controller {},
                execution: ExecutionRef::Current {},
                at: SpellCountTime::AtPlay,
            },
            *threshold,
        ),
        ast::ModeCondition::Necro(threshold) => at_least(
            NatFrozen::NecroCharge {
                player: PlayerRef::Controller {},
                execution: ExecutionRef::Current {},
                at: SpellCountTime::AtPlay,
            },
            *threshold,
        ),
    };
    Ok((
        Expr::Compute(Box::new(NatOperation::Conditional {
            condition,
            then_value: Expr::Literal(Nat(changed)),
            else_value: Expr::Literal(Nat(number)),
        })),
        Cardinality {
            minimum: Nat(1),
            maximum: None,
        },
    ))
}

fn quantity(
    exact: Option<u64>,
    upto: Option<u64>,
    path: &str,
) -> Result<(u64, bool), LoweringError> {
    match (exact, upto) {
        (Some(n), None) => Ok((n, true)),
        (None, Some(n)) => Ok((n, false)),
        _ => Err(unsupported(path)),
    }
}

/// Only one top-level mode group is admitted; other instructions stay in the body.
pub(super) fn choice_body(body: &ast::Body, path: &str) -> Result<bool, LoweringError> {
    if body.steps.iter().any(|step| matches!(step, ast::Step::If(branch)
        if contains_choice(&branch.then) || branch.r#else.as_ref().is_some_and(|continuation| contains_choice(continuation)))) {
        return trigger_choice(body, true, path);
    }
    match body
        .steps
        .iter()
        .filter(|step| matches!(step, ast::Step::Choice(_)))
        .count()
    {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(unsupported(path)),
    }
}

#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "Only steps exposing a mode in this scope affect the triggered choice."
)]
fn contains_choice(steps: &[ast::Step]) -> bool {
    steps.iter().any(|step| match step {
        ast::Step::Choice(_) => true,
        ast::Step::Repeat(repeat) => contains_choice(&repeat.steps),
        ast::Step::Simultaneous(batch) => contains_choice(&batch.steps),
        ast::Step::Pay(payment) => contains_choice(&payment.steps),
        ast::Step::Optional(optional) => {
            contains_choice(&optional.steps)
                || optional
                    .then
                    .as_ref()
                    .is_some_and(|continuation| contains_choice(continuation))
        }
        ast::Step::EachPlayer(each) => each.stages.iter().any(|stage| contains_choice(stage)),
        ast::Step::If(branch) => {
            contains_choice(&branch.then)
                || branch
                    .r#else
                    .as_ref()
                    .is_some_and(|else_steps| contains_choice(else_steps))
        }
        ast::Step::ByKind(by_kind) => {
            contains_choice(&by_kind.leader) || contains_choice(&by_kind.follower)
        }
        _ => false,
    })
}

pub(super) fn trigger_choice(
    body: &ast::Body,
    triggered: bool,
    path: &str,
) -> Result<bool, LoweringError> {
    if !triggered || !contains_choice(&body.steps) {
        return Ok(false);
    }
    match body.steps.as_slice() {
        [ast::Step::Choice(_)] => Ok(true),
        [ast::Step::If(branch)]
            if branch.r#else.is_none()
                && matches!(branch.then.as_slice(), [ast::Step::Choice(choice)]
                    if choice.n == Some(1) && choice.options.len() == 1
                        && choice.instead.is_none() && choice.upto.is_none()
                        && choice.exclude_chosen.is_none()) =>
        {
            // Well-formedness checks that the guard can be read before targets are declared.
            Ok(true)
        }
        [ast::Step::If(branch)]
            if (matches!(
                branch.cond,
                ast::Condition::Awakened(true)
                    | ast::Condition::EnteredFrom(_)
                    | ast::Condition::Combo(_)
            ) || matches!(&branch.cond, ast::Condition::Not(inner) if matches!(inner.as_ref(), ast::Condition::EnteredFrom(_))))
                && branch.r#else.is_none()
                && matches!(branch.then.as_slice(), [ast::Step::Choice(_)]) =>
        {
            Ok(true)
        }
        _ => Err(unsupported(path)),
    }
}

fn target_players(side: &ast::Side, path: &str) -> Result<PlayerSet, LoweringError> {
    Ok(PlayerSet {
        relative_to: PlayerRef::Controller {},
        relation: side.relation().ok_or_else(|| unsupported(path))?,
        cardinality: Cardinality {
            minimum: Nat(0),
            maximum: None,
        },
        text_quantifier: TextQuantifier::Implicit,
    })
}

/// 「自分のリーダーか自分の場の(他の／特徴)フォロワー」 written as a bare leader branch and one
/// follower branch of the same player is the `leader_or` target with that follower filter.
fn leader_or_union(target: &ast::Target) -> Option<ast::Target> {
    let [first, second] = target.any_of.as_deref()? else {
        return None;
    };
    let (leader, follower) = if first.leader.is_some() {
        (first, second)
    } else {
        (second, first)
    };
    let side = leader.leader?;
    let bare_leader = ast::TargetQuery {
        leader: None,
        ..leader.clone()
    };
    if !bare_query(&bare_leader)
        || follower.leader.is_some()
        || follower.leaders.is_some()
        || follower.leader_or
        || follower.observation.is_some()
        || !matches!(follower.kind, Some(ast::SearchKind::Follower))
        || !matches!(
            follower.zone,
            None | Some(ast::TargetZone::Single(ast::TargetSingleZone::Field))
        )
        || !matches!(
            (side, &follower.who),
            (ast::LeaderSide::Controller, Some(ast::Side::Controller))
                | (ast::LeaderSide::Opponent, Some(ast::Side::Opponent))
        )
    {
        return None;
    }
    let mut normalized = target.clone();
    normalized.any_of = None;
    normalized.from = ast::TargetQuery {
        leader_or: true,
        ..follower.clone()
    };
    Some(normalized)
}

/// No filter at all, so a leader branch adds nothing but the leader itself.
const fn bare_query(query: &ast::TargetQuery) -> bool {
    // Exhaustive so a new query field cannot be silently dropped from the leader branch.
    let ast::TargetQuery {
        has_trigger: None,
        except: None,
        alias: None,
        r#where: None,
        observation: None,
        who: None,
        zone: None,
        leader: None,
        leaders: None,
        leader_or: false,
        kind: None,
        keyword: None,
        not_keyword: None,
        attacking_own_leader: None,
        r#trait: None,
        traits_all,
        traits_any: None,
        token: None,
        class: None,
        not_class: None,
        name: None,
        names,
        name_contains: None,
        other: false,
        not_same_name_as_this: false,
        cost_eq: None,
        cost_le: None,
        cost_ge: None,
        orig_cost_eq: None,
        orig_cost_le: None,
        orig_cost_ge: None,
        hp_le: None,
        power_le: None,
        power_ge: None,
        has_evolve: None,
        boxed: None,
        acted: None,
        evolved: None,
        entered_this_turn: None,
        face_up: None,
    } = query
    else {
        return false;
    };
    traits_all.is_empty() && names.is_empty()
}

fn recipient_players(query: &ast::TargetQuery, path: &str) -> Result<PlayerSet, LoweringError> {
    let players = if let Some(leader) = query.leader {
        if query.has_evolve.is_some()
            || query.who.is_some()
            || query.zone.is_some()
            || query.kind.is_some()
            || query.leader_or
            || query.leaders.is_some()
        {
            return Err(unsupported(path));
        }
        PlayerSet {
            relative_to: PlayerRef::Controller {},
            relation: match leader {
                ast::LeaderSide::Controller => PlayerRelation::SelfPlayer,
                ast::LeaderSide::Opponent => PlayerRelation::Opponents,
            },
            cardinality: Cardinality {
                minimum: Nat(0),
                maximum: None,
            },
            text_quantifier: TextQuantifier::Implicit,
        }
    } else if let Some(leaders) = &query.leaders {
        if query.has_evolve.is_some()
            || query.who.is_some()
            || query.zone.is_some()
            || query.kind.is_some()
            || query.leader_or
        {
            return Err(unsupported(path));
        }
        target_players(
            match leaders {
                ast::LeaderGroup::All => &ast::Side::All,
                ast::LeaderGroup::Opponents => &ast::Side::Opponent,
            },
            path,
        )?
    } else {
        if !matches!(query.kind, Some(ast::SearchKind::Follower)) {
            return Err(unsupported(path));
        }
        target_players(query.who.as_ref().ok_or_else(|| unsupported(path))?, path)?
    };
    Ok(players)
}

/// The printed total original cost cap of every selected card (元のコストの合計がN以下).
fn original_cost_cap(
    target: &ast::Target,
    path: &str,
) -> Result<Option<super::super::AggregateBound>, LoweringError> {
    target
        .cost_sum_le
        .map(|limit| original_cost_bound(limit, path))
        .transpose()
}

pub(super) fn original_cost_bound(
    limit: u64,
    path: &str,
) -> Result<super::super::AggregateBound, LoweringError> {
    Ok(super::super::AggregateBound {
        property: super::super::NumericProperty::OriginalCost,
        comparison: Comparison::LessEqual,
        value: Expr::Literal(Int(
            i64::try_from(limit).map_err(|_overflow| unsupported(path))?
        )),
    })
}

fn target_cardinality(target: &ast::Target, path: &str) -> Result<Cardinality, LoweringError> {
    if target.n.is_some() && target.upto.is_some() {
        return Err(unsupported(path));
    }
    if let Some(ast::NumericArgument::Expression(_)) = target.n.as_ref().or(target.upto.as_ref()) {
        if target.any {
            return Err(unsupported(path));
        }
        return Ok(Cardinality {
            minimum: Nat(0),
            maximum: None,
        });
    }
    match (
        target.n.as_ref().and_then(ast::NumericArgument::literal),
        target.upto.as_ref().and_then(ast::NumericArgument::literal),
        target.any,
    ) {
        (Some(n), None, false) => Ok(Cardinality {
            minimum: Nat(n),
            maximum: Some(Nat(n)),
        }),
        (None, Some(n), false) => Ok(Cardinality {
            minimum: Nat(0),
            maximum: Some(Nat(n)),
        }),
        (None, None, true) => Ok(Cardinality {
            minimum: Nat(0),
            maximum: None,
        }),
        _ => Err(unsupported(path)),
    }
}

/// One branch keeps its filter; a union ORs filtered branches of the same Look.
fn observed_predicate(
    branches: &[ast::TargetQuery],
    candidate: Binding<ObjectRef>,
) -> Option<Expr<Bool>> {
    if branches.iter().any(|q| {
        q.cost_le
            .as_ref()
            .is_some_and(ast::NumericArgument::is_dynamic)
            || q.orig_cost_le
                .as_ref()
                .is_some_and(ast::NumericArgument::is_dynamic)
    }) {
        return None;
    }
    let mut predicates = branches
        .iter()
        .map(|branch| {
            let predicate = super::selection::field_filter(
                &super::selection::ObjectFilter::from(branch),
                candidate,
            );
            if let Some(except) = &branch.except {
                if except.name.is_empty()
                    || branch.observation.as_deref() != Some(except.observation.as_str())
                    || branch.not_same_name_as_this
                {
                    return None;
                }
                let excluded = super::selection::field_filter(
                    &super::selection::ObjectFilter {
                        name: Some(&except.name),
                        ..super::selection::ObjectFilter::default()
                    },
                    candidate,
                );
                Some(Expr::Compute(Box::new(Predicate::And {
                    predicates: vec![
                        predicate,
                        Expr::Compute(Box::new(Predicate::Not {
                            predicate: excluded,
                        })),
                    ],
                })))
            } else if branch.not_same_name_as_this {
                Some(super::search::exclude_source_name(predicate, candidate))
            } else {
                Some(predicate)
            }
        })
        .collect::<Option<Vec<_>>>()?;
    if predicates.len() == 1 {
        return predicates.pop();
    }
    // An unfiltered branch would make the union a plain choice from the whole Look.
    if predicates
        .iter()
        .any(|predicate| matches!(predicate, Expr::Literal(_)))
    {
        return None;
    }
    Some(Expr::Compute(Box::new(Predicate::Or { predicates })))
}

const fn distinct_property(by: &ast::ChoiceDistinct) -> ObjectProperty {
    match by {
        ast::ChoiceDistinct::Name => ObjectProperty::Names,
        ast::ChoiceDistinct::Class => ObjectProperty::Class,
    }
}

fn ability_holder_target(target: &ast::Target, cardinality: Cardinality) -> bool {
    matches!(
        target.from.zone,
        Some(ast::TargetZone::Single(ast::TargetSingleZone::Field))
    ) && matches!(target.from.who, Some(ast::Side::Controller))
        && matches!(target.from.kind, Some(ast::SearchKind::Follower))
        && !target.from.leader_or
        && cardinality
            == (Cardinality {
                minimum: Nat(1),
                maximum: Some(Nat(1)),
            })
}
