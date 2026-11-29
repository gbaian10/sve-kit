use super::Node;
use super::receipt_members::{
    MemberCard, MemberView, distinct_cost_receipt, local_receipt, members,
};
use super::{Execution, Game, Result, invalid, unsupported};
use crate::ir::observation_selection::{HandPickSeat, private_look_choice};
use crate::ir::receipt_reads;
use crate::ir::{
    AbilitiesRead, Binding, Bool, Capture, CardName, CharacteristicPatch, CharacteristicView,
    ClassRead, Comparison, Expr, Info, Int, IntOperation, KindRead, MemberProjection,
    MovementReceipt, NamesRead, NumberRead, NumericChange, NumericProperty, ObjectProperty,
    ObjectReceipt, ObjectView, Predicate, ReceiptId, ReceiptLocation, RuntimeObjectView,
    TraitsRead,
};
use crate::ir::{Action, ChoiceDomain, Control, DecisionKind, ScopeId, Selector, ZoneKind};
use crate::ir::{DamageAmount, MoveDestination, Nat, NatOperation, OwnerZone, PlayerRef};
use alloc::collections::{BTreeMap, BTreeSet};
use core::convert::identity;

/// Discards and Fusion costs have public before-members. Deck moves need a checked producer.
pub(super) fn check(
    receipt: &ObjectReceipt,
    projection: MemberProjection,
    member: Binding<RuntimeObjectView>,
    predicate: &Expr<Bool>,
) -> Result<()> {
    if !matches!(
        receipt,
        ObjectReceipt::Movement {
            receipt: MovementReceipt::Discard { .. }
        } | ObjectReceipt::Fusion { .. }
    ) {
        return Err(unsupported(
            "receipt member condition without a checked producer",
        ));
    }
    check_shape(receipt, projection, member, predicate)
}

fn check_shape(
    receipt: &ObjectReceipt,
    projection: MemberProjection,
    member: Binding<RuntimeObjectView>,
    predicate: &Expr<Bool>,
) -> Result<()> {
    if !matches!(receipt,
        ObjectReceipt::Movement { receipt: MovementReceipt::Move { receipt } }
            if matches!(receipt.location(), ReceiptLocation::Iteration { .. }))
    {
        local_receipt(receipt)?;
    }
    if projection != MemberProjection::Before {
        return Err(unsupported("receipt member projection"));
    }
    matches(predicate, member, None, None).map(|_| ())
}

/// Only previously proven producers authorize the corresponding member reads.
#[derive(Default)]
pub(super) struct ReceiptReads {
    looks: Vec<Binding<Selector>>,
    moves: BTreeSet<ReceiptId>,
    field_cemetery: BTreeSet<ReceiptId>,
    field_follower_choices: BTreeSet<(ScopeId, u64)>,
    buried_followers: BTreeSet<ReceiptId>,
    cemetery: BTreeSet<ReceiptId>,
    ex: BTreeSet<ReceiptId>,
    field: BTreeSet<ReceiptId>,
    observations: BTreeSet<ReceiptId>,
    published: BTreeSet<ReceiptId>,
    revealed: BTreeSet<ReceiptId>,
    hand_picks: BTreeMap<(ScopeId, u64), HandPickSeat>,
    joint_reveals: BTreeSet<ReceiptId>,
}

impl ReceiptReads {
    /// Keeps producer evidence in program order, separate from the member data.
    pub(super) fn record(&mut self, node: &Node) {
        self.record_joint_reveal(node);
        self.record_burial(node);
        match node {
            Node::Decision { decision } if private_look_choice(decision) => {
                if let ChoiceDomain::Objects { binding, .. } = &decision.domain {
                    self.looks.push(*binding);
                }
            }
            Node::Instruction { instruction } => {
                if instruction.precondition.is_none()
                    && receipt_reads::field_cemetery(&instruction.action)
                {
                    self.field_cemetery.insert(instruction.receipt);
                }
                if instruction.precondition.is_none()
                    && matches!(instruction.action, Action::Look { .. })
                {
                    self.observations.insert(instruction.receipt);
                }
                if let Action::Reveal { objects } = &instruction.action
                    && instruction.precondition.is_none()
                    && let Some(id) = super::reveal::look_receipt(objects)
                    && self.observations.contains(&id)
                {
                    self.published.insert(id);
                }
                if instruction.precondition.is_none()
                    && matches!(&instruction.action, Action::Reveal {
                        objects: objects @ Selector::Zone { zone: ZoneKind::Hand, .. }
                    } if super::reveal::check_objects(objects).is_ok())
                {
                    self.revealed.insert(instruction.receipt);
                }
                let looked = matches!(&instruction.action,
                    Action::Move { objects: Selector::Bound { reference }, .. }
                        if self.looks.contains(reference))
                    || matches!(&instruction.action, Action::Move { objects, .. } if super::reveal::look_receipt(objects).is_some_and(|id| self.published.contains(&id)));
                if looked || super::movement::deck_top(&instruction.action).is_some() {
                    self.moves.insert(instruction.receipt);
                    if let Action::Move { movement, .. } = &instruction.action {
                        if movement.to
                            == (MoveDestination::Owners {
                                zone: OwnerZone::Ex,
                            })
                            || matches!(&movement.to, MoveDestination::Shared { zone }
                            if zone.player == (PlayerRef::Controller {}) && zone.kind == ZoneKind::Ex)
                        {
                            self.ex.insert(instruction.receipt);
                        }
                        if super::movement::field_move(movement) {
                            self.field.insert(instruction.receipt);
                        }
                    }
                    if matches!(&instruction.action, Action::Move { objects: Selector::Ordered { zone, .. }, movement, .. }
                        if zone.kind == ZoneKind::Deck && zone.player == (PlayerRef::Controller {}) && movement.to == (MoveDestination::Owners { zone: OwnerZone::Cemetery }))
                    {
                        self.cemetery.insert(instruction.receipt);
                    }
                }
            }
            _ => {}
        }
    }

    fn record_burial(&mut self, node: &Node) {
        match node {
            Node::Decision { decision }
                if matches!(decision.kind, DecisionKind::ResolutionChoice { .. }) =>
            {
                if let ChoiceDomain::Objects {
                    constraint,
                    binding,
                    ..
                } = &decision.domain
                    && constraint.cardinality.maximum == Some(Nat(1))
                    && let [group] = constraint.groups.as_slice()
                    && super::aggregates::check(&group.selector, NumericProperty::Life).is_ok()
                {
                    self.field_follower_choices.insert(binding.key());
                }
            }
            Node::Instruction { instruction } => {
                if instruction.precondition.is_none()
                    && let Some(Selector::Bound { reference }) =
                        receipt_reads::cemetery_put(&instruction.action)
                    && self.field_follower_choices.contains(&reference.key())
                {
                    self.buried_followers.insert(instruction.receipt);
                }
            }
            _ => {}
        }
    }

    fn record_joint_reveal(&mut self, node: &Node) {
        match node {
            Node::Decision { decision } => {
                if let ChoiceDomain::Objects { binding, .. } = &decision.domain
                    && let Some(seat) = HandPickSeat::choice(decision)
                {
                    self.hand_picks.insert(binding.key(), seat);
                }
            }
            Node::Instruction { instruction } if instruction.precondition.is_none() => {
                if let Action::Reveal { objects } = &instruction.action
                    && let Some(picks) = super::reveal::hand_pick_pair(objects)
                    && self.valid_hand_pick_pair(picks)
                {
                    self.joint_reveals.insert(instruction.receipt);
                }
            }
            _ => {}
        }
    }

    fn valid_hand_pick_pair(&self, [active, non_active]: [Binding<Selector>; 2]) -> bool {
        self.hand_picks.get(&active.key()) == Some(&HandPickSeat::Active)
            && self.hand_picks.get(&non_active.key()) == Some(&HandPickSeat::NonActive)
    }

    /// Masks reads only after their deck movement producers are proven.
    pub(super) fn mask(&self, node: &Node) -> Result<Node> {
        if let Node::Instruction { instruction } = node
            && let Action::Reveal { objects } = &instruction.action
            && let Some(picks) = super::reveal::hand_pick_pair(objects)
            && !self.valid_hand_pick_pair(picks)
        {
            return Err(unsupported(
                "simultaneous reveal needs one choice from each hand",
            ));
        }
        let mut inspected = node.clone();
        if let Node::Instruction { instruction } = &inspected
            && let Action::SummonRevealed { ranked, .. } = &instruction.action
            && !matches!(ranked.location(), ReceiptLocation::Local { id } if self.joint_reveals.contains(id))
        {
            return Err(unsupported(
                "cost-ranked summon needs a simultaneous hand reveal",
            ));
        }
        self.mask_published_numbers(&mut inspected)?;
        if let Node::Control {
            control: Control::If { condition, .. },
        } = &mut inspected
        {
            self.mask_condition(condition)?;
        }
        if let Node::Instruction { instruction } = &mut inspected
            && let Action::Life {
                change: NumericChange::Add { amount },
                ..
            }
            | Action::Damage {
                amount: DamageAmount::Uniform { amount },
                ..
            } = &mut instruction.action
            && let Expr::Compute(operation) = amount
            && let IntOperation::Sum { objects, property } = operation.as_ref()
            && let Some((id, zone)) = super::aggregates::followed_sum_plan(objects, *property)
            && match zone {
                ZoneKind::Ex => self.ex.contains(&id),
                ZoneKind::Field => self.field.contains(&id),
                _ => false,
            }
        {
            *amount = Expr::Literal(Int(0));
        }
        if let Node::Instruction { instruction } = &mut inspected
            && let Action::Damage {
                amount: DamageAmount::Uniform { amount },
                ..
            } = &mut instruction.action
            && let Expr::Compute(operation) = amount
            && let IntOperation::FromNat {
                value: Expr::Compute(operation),
            } = operation.as_mut()
            && let NatOperation::ReceiptCount {
                receipt,
                projection,
                member,
                predicate,
            } = operation.as_ref()
        {
            let id = local_receipt(receipt)?;
            let produced = match receipt {
                ObjectReceipt::Look { .. } => self.published.contains(&id),
                ObjectReceipt::Movement {
                    receipt: MovementReceipt::Move { .. },
                } => self.cemetery.contains(&id),
                _ => false,
            };
            if !produced {
                return Err(unsupported("damage count without a checked producer"));
            }
            check_count(receipt, *projection, *member, predicate)?;
            *amount = Expr::Literal(Int(0));
        }
        Ok(inspected)
    }

    fn mask_number(&self, number: &mut Expr<Int>, deck_count: bool) -> Result<()> {
        if let Expr::Compute(operation) = number {
            match operation.as_mut() {
                IntOperation::Sum { objects, property }
                    if super::reveal::look_sum(objects, *property).is_some() =>
                {
                    let id = super::reveal::look_sum(objects, *property)
                        .ok_or_else(|| unsupported("public cost sum"))?;
                    if !self.published.contains(&id) {
                        return Err(unsupported("cost sum before revelation"));
                    }
                    *number = Expr::Literal(Int(0));
                }
                IntOperation::Sum {
                    objects:
                        Selector::ReceiptMembers {
                            receipt:
                                receipt @ ObjectReceipt::Movement {
                                    receipt: MovementReceipt::Move { .. },
                                },
                            projection: MemberProjection::Before,
                        },
                    property: property @ (NumericProperty::OriginalCost | NumericProperty::Life),
                } => {
                    self.check_move_sum(receipt, *property)?;
                    *number = Expr::Literal(Int(0));
                }
                IntOperation::FromNat {
                    value: Expr::Compute(natural),
                } => match natural.as_ref() {
                    NatOperation::ReceiptCount {
                        receipt,
                        projection,
                        member,
                        predicate,
                    } if deck_count
                        && matches!(
                            receipt,
                            ObjectReceipt::Movement {
                                receipt: MovementReceipt::Move { .. }
                            } | ObjectReceipt::Reveal { .. }
                        ) =>
                    {
                        let id = local_receipt(receipt)?;
                        let produced = match receipt {
                            ObjectReceipt::Movement {
                                receipt: MovementReceipt::Move { .. },
                            } => self.cemetery.contains(&id),
                            ObjectReceipt::Reveal { .. } => self.revealed.contains(&id),
                            _ => false,
                        };
                        if !produced {
                            return Err(unsupported("filtered count without a checked producer"));
                        }
                        check_count(receipt, *projection, *member, predicate)?;
                        *number = Expr::Literal(Int(0));
                    }
                    NatOperation::DistinctCount {
                        objects,
                        property: ObjectProperty::Names,
                    } if let Some(id) = super::reveal::look_receipt(objects) => {
                        if !self.published.contains(&id) {
                            return Err(unsupported("distinct names before revelation"));
                        }
                        *number = Expr::Literal(Int(0));
                    }
                    NatOperation::DistinctCount {
                        objects:
                            Selector::ReceiptMembers {
                                receipt,
                                projection,
                            },
                        property: ObjectProperty::Cost,
                    } => {
                        let id = distinct_cost_receipt(receipt, *projection)?;
                        if !self.cemetery.contains(&id) {
                            return Err(unsupported(
                                "distinct original costs without an own deck-to-cemetery producer",
                            ));
                        }
                        *number = Expr::Literal(Int(0));
                    }
                    _ => {}
                },
                IntOperation::Arithmetic { arguments, .. } => {
                    for argument in arguments {
                        self.mask_number(argument, deck_count)?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn check_move_sum(&self, receipt: &ObjectReceipt, property: NumericProperty) -> Result<()> {
        let id = local_receipt(receipt)?;
        let (producers, error) = if property == NumericProperty::Life {
            (
                &self.buried_followers,
                "defense sum without a checked burial",
            )
        } else {
            (
                &self.cemetery,
                "original cost sum without deck-to-cemetery movement",
            )
        };
        if !producers.contains(&id) {
            return Err(unsupported(error));
        }
        Ok(())
    }

    fn mask_change(&self, change: &mut NumericChange) -> Result<()> {
        match change {
            NumericChange::Add { amount } | NumericChange::Set { amount } => {
                self.mask_number(amount, false)
            }
            NumericChange::SetOriginal {} => Ok(()),
        }
    }

    fn mask_patch(&self, patch: &mut CharacteristicPatch) -> Result<()> {
        match patch {
            CharacteristicPatch::Numeric { change, .. } => self.mask_change(change),
            CharacteristicPatch::Combined { patches } => {
                for component in patches {
                    self.mask_patch(component)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn mask_published_numbers(&self, node: &mut Node) -> Result<()> {
        match node {
            Node::Capture {
                capture: Capture::Integer { value, .. },
            } => self.mask_number(value, false),
            Node::Instruction { instruction } => match &mut instruction.action {
                Action::Damage {
                    amount: DamageAmount::Uniform { amount },
                    ..
                } => self.mask_number(amount, false),
                Action::Resource { amount, .. } => self.mask_number(amount, true),
                Action::Life { change, .. } => self.mask_change(change),
                Action::Modify { patch, .. } => self.mask_patch(patch),
                _ => Ok(()),
            },
            _ => Ok(()),
        }
    }

    fn mask_condition(&self, condition: &mut Expr<Bool>) -> Result<()> {
        let Expr::Compute(predicate) = condition else {
            return Ok(());
        };
        match predicate.as_mut() {
            Predicate::And { predicates } | Predicate::Or { predicates } => {
                for child in predicates {
                    self.mask_condition(child)?;
                }
            }
            Predicate::Not { predicate } => self.mask_condition(predicate)?,
            Predicate::ReceiptAny {
                receipt: receipt @ ObjectReceipt::Look { .. },
                projection,
                member,
                predicate,
            } => {
                if !self.published.contains(&local_receipt(receipt)?) {
                    return Err(unsupported("look condition without revelation"));
                }
                check_shape(receipt, *projection, *member, predicate)?;
                *condition = Expr::Literal(Bool(false));
            }
            Predicate::CompareInt { left, right, .. } => {
                self.mask_number(left, true)?;
                self.mask_number(right, true)?;
            }
            Predicate::ReceiptAny {
                receipt:
                    receipt @ ObjectReceipt::Movement {
                        receipt: MovementReceipt::Move { .. },
                    },
                projection,
                member,
                predicate,
            } => {
                let id = local_receipt(receipt)?;
                let field = self.field_cemetery.contains(&id);
                if !field && !self.moves.contains(&id) {
                    return Err(unsupported(
                        "receipt member condition outside a checked movement",
                    ));
                }
                if field {
                    check_original_predicate(predicate, *member)?;
                }
                check_shape(receipt, *projection, *member, predicate)?;
                *condition = Expr::Literal(Bool(false));
            }
            _ => {}
        }
        Ok(())
    }
}

pub(super) fn any(
    game: &Game,
    execution: &Execution,
    receipt: &ObjectReceipt,
    projection: MemberProjection,
    member: Binding<RuntimeObjectView>,
    predicate: &Expr<Bool>,
) -> Result<bool> {
    check_shape(receipt, projection, member, predicate)?;
    let destination = match receipt {
        ObjectReceipt::Movement {
            receipt: MovementReceipt::Move { receipt },
        } if matches!(receipt.location(), ReceiptLocation::Iteration { .. }) => {
            Some(ZoneKind::Cemetery)
        }
        _ => None,
    };
    let members = members(game, execution, receipt, destination)?;
    for view in &members {
        let card = view.card();
        if matches(predicate, member, card, Some((game, execution, view)))? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn check_count(
    receipt: &ObjectReceipt,
    projection: MemberProjection,
    member: Binding<RuntimeObjectView>,
    predicate: &Expr<Bool>,
) -> Result<()> {
    if matches!(
        receipt,
        ObjectReceipt::Fusion { .. } | ObjectReceipt::Reveal { .. } | ObjectReceipt::Look { .. }
    ) {
        return check_shape(receipt, projection, member, predicate);
    }
    if !matches!(
        receipt,
        ObjectReceipt::Movement {
            receipt: MovementReceipt::Move { .. }
        }
    ) {
        return Err(unsupported("filtered deck movement count"));
    }
    check_shape(receipt, projection, member, predicate)
}

pub(super) fn count(
    game: &Game,
    execution: &Execution,
    receipt: &ObjectReceipt,
    projection: MemberProjection,
    member: Binding<RuntimeObjectView>,
    predicate: &Expr<Bool>,
) -> Result<Nat> {
    check_count(receipt, projection, member, predicate)?;
    let destination =
        matches!(receipt, ObjectReceipt::Movement { .. }).then_some(ZoneKind::Cemetery);
    let members = members(game, execution, receipt, destination)?;
    let mut count = 0_u64;
    for view in &members {
        let card = view.card();
        if matches(predicate, member, card, Some((game, execution, view)))? {
            count = count
                .checked_add(1)
                .ok_or_else(|| invalid("receipt member count overflow"))?;
        }
    }
    Ok(Nat(count))
}

fn snapshot(object: &ObjectView, member: Binding<RuntimeObjectView>) -> Result<()> {
    if !matches!(object,ObjectView::Snapshot{value} if value.as_ref()==&Expr::Bound(member)) {
        return Err(unsupported("receipt member snapshot"));
    }
    Ok(())
}

fn matches(
    expression: &Expr<Bool>,
    member: Binding<RuntimeObjectView>,
    characters: Option<&MemberCard>,
    original: Option<(&Game, &Execution, &MemberView)>,
) -> Result<bool> {
    let Expr::Compute(predicate) = expression else {
        return match expression {
            Expr::Literal(Bool(value)) => Ok(*value),
            _ => Err(unsupported("receipt member predicate")),
        };
    };
    match predicate.as_ref() {
        Predicate::And { predicates } | Predicate::Or { predicates } => {
            // Validate every branch even when an earlier value determines the result.
            let values = predicates
                .iter()
                .map(|item| matches(item, member, characters, original))
                .collect::<Result<Vec<_>>>()?;
            Ok(if matches!(predicate.as_ref(), Predicate::And { .. }) {
                values.into_iter().all(identity)
            } else {
                values.into_iter().any(identity)
            })
        }
        Predicate::Not { predicate } => {
            matches(predicate, member, characters, original).map(|value| !value)
        }
        value @ (Predicate::CompareInt { .. } | Predicate::CompareNat { .. }) => {
            cost_comparison(value, member, original)
        }
        Predicate::KindEquals {
            left: Expr::Live(read),
            right: Expr::Literal(expected),
        } => {
            let KindRead::Kind { object, .. } = read.as_ref();
            snapshot(object, member)?;
            Ok(characters.is_some_and(|characters| characters.kind == *expected))
        }
        Predicate::ClassEquals {
            left: Expr::Live(read),
            right: Expr::Literal(expected),
        } => {
            let ClassRead::Class { object, .. } = read.as_ref();
            snapshot(object, member)?;
            Ok(
                characters.is_some_and(|characters| match (&characters.class, expected) {
                    (Some(actual), Info::Present(expected)) => actual == expected,
                    (None, Info::AbsentByRules) => true,
                    _ => false,
                }),
            )
        }
        Predicate::HasAbility {
            abilities: Expr::Live(read),
            predicate,
        } if predicate.kind.is_none()
            && predicate.except.is_empty()
            && predicate.holder.is_none()
            && predicate.origin.is_none()
            && let Some(keyword) = predicate.keyword =>
        {
            let AbilitiesRead::Abilities { object, .. } = read.as_ref();
            snapshot(object, member)?;
            original.map_or(Ok(false), |(game, execution, view)| {
                let card = &game.object(execution.object_id(view.before)?)?.card;
                Ok(game.internal_print_has_keyword(card, 0, keyword))
            })
        }
        Predicate::HasTrait {
            traits: Expr::Live(read),
            trait_id,
        } => {
            let TraitsRead::Traits { object, .. } = read.as_ref();
            snapshot(object, member)?;
            Ok(characters.is_some_and(|card| trait_id.matches_any(&card.traits)))
        }
        Predicate::NamesIntersect {
            left: Expr::Live(read),
            right: Expr::Literal(expected),
        } => {
            let NamesRead::Names { object } = read.as_ref();
            snapshot(object, member)?;
            Ok(characters.is_some_and(|characters| {
                characters.names.iter().any(|name| expected.contains(name))
            }))
        }
        Predicate::NameEquals {
            object,
            name: name @ Expr::Bound(_),
        } => declared_name_matches(object, name, member, characters, original),
        Predicate::NameContains {
            object,
            name: Expr::Literal(name),
        } => {
            snapshot(object, member)?;
            Ok(characters.is_some_and(|characters| {
                characters
                    .names
                    .iter()
                    .any(|candidate| candidate.0.contains(&name.0))
            }))
        }
        _ => Err(unsupported("receipt member predicate shape")),
    }
}

fn declared_name_matches(
    object: &ObjectView,
    name: &Expr<CardName>,
    member: Binding<RuntimeObjectView>,
    characters: Option<&MemberCard>,
    original: Option<(&Game, &Execution, &MemberView)>,
) -> Result<bool> {
    snapshot(object, member)?;
    let (Some(characters), Some((game, execution, _))) = (characters, original) else {
        return Ok(false);
    };
    Ok(characters.names.contains(&execution.name(game, name)?))
}

#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "Receipt costs use a closed original-cost comparison grammar."
)]
fn cost_comparison(
    predicate: &Predicate,
    member: Binding<RuntimeObjectView>,
    original: Option<(&Game, &Execution, &MemberView)>,
) -> Result<bool> {
    match predicate {
        Predicate::CompareInt {
            left: Expr::Compute(operation),
            comparison,
            right: Expr::Literal(Int(threshold)),
        } if *threshold >= 0
            && matches!(comparison, Comparison::Equal | Comparison::GreaterEqual) =>
        {
            original_cost_matches(operation, member, *comparison, *threshold, original)
        }
        Predicate::CompareInt {
            left: Expr::Compute(operation),
            comparison,
            right: right @ Expr::Bound(_),
        } if matches!(comparison, Comparison::Equal | Comparison::GreaterEqual) => {
            original_cost_matches(operation, member, *comparison, 0, None)?;
            let Some((game, execution, view)) = original else {
                return Ok(false);
            };
            Ok(super::values::compare(
                view.original_cost(game, execution)?,
                *comparison,
                execution.integer(game, right)?.0,
            ))
        }
        Predicate::CompareNat {
            left: Expr::Compute(operation),
            comparison,
            right: right @ (Expr::Bound(_) | Expr::Literal(_)),
        } if matches!(comparison, Comparison::Equal | Comparison::GreaterEqual) => {
            let NatOperation::CheckedInt {
                value: Expr::Compute(cost),
            } = operation.as_ref()
            else {
                return Err(unsupported("receipt natural original cost"));
            };
            original_cost_matches(cost, member, *comparison, 0, None)?;
            let Some((game, execution, view)) = original else {
                return Ok(false);
            };
            let printed_cost =
                u64::try_from(view.original_cost(game, execution)?).map_err(invalid)?;
            Ok(super::values::compare(
                printed_cost,
                *comparison,
                execution.natural(game, right)?.0,
            ))
        }
        _ => Err(unsupported("receipt member cost comparison")),
    }
}

fn original_cost_matches(
    operation: &IntOperation,
    member: Binding<RuntimeObjectView>,
    comparison: Comparison,
    threshold: i64,
    original: Option<(&Game, &Execution, &MemberView)>,
) -> Result<bool> {
    let IntOperation::InformationOrZero {
        information:
            NumberRead::Cost {
                object,
                view: CharacteristicView::Original,
            },
    } = operation
    else {
        return Err(unsupported("receipt member original cost comparison"));
    };
    snapshot(object, member)?;
    let Some((game, execution, view)) = original else {
        return Ok(false);
    };
    let cost = view.original_cost(game, execution)?;
    Ok(super::values::compare(cost, comparison, threshold))
}

fn check_original_predicate(
    predicate: &Expr<Bool>,
    member: Binding<RuntimeObjectView>,
) -> Result<()> {
    let Expr::Compute(predicate) = predicate else {
        return match predicate {
            Expr::Literal(_) => Ok(()),
            _ => Err(unsupported("field receipt original cost condition")),
        };
    };
    match predicate.as_ref() {
        Predicate::And { predicates } | Predicate::Or { predicates } => {
            for child in predicates {
                check_original_predicate(child, member)?;
            }
            Ok(())
        }
        Predicate::Not { predicate } => check_original_predicate(predicate, member),
        Predicate::CompareInt {
            left: Expr::Compute(operation),
            comparison,
            right: Expr::Literal(Int(threshold)),
        } if *threshold >= 0
            && matches!(comparison, Comparison::Equal | Comparison::GreaterEqual) =>
        {
            original_cost_matches(operation, member, *comparison, *threshold, None).map(|_| ())
        }
        _ => Err(unsupported("field receipt only retains original printing")),
    }
}
