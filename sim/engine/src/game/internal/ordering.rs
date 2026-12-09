//! Private observations and one frozen, same-owner deck permutation.

use crate::game::internal::player::CandidateLinks;
use crate::game::player::Viewer;
use crate::game::player::observation::{ObservedZone, viewer};
use crate::game::player::{OrderDirection, OrderQuestion, SelectionDestination};
use crate::game::{Member, Zone};
use crate::ir::{phase_restrictions, play_restrictions};

use super::{
    Execution, Game, InputDomain, InstructionOutcome, Result, Wait, invalid, seat_name, unsupported,
};
use crate::ir::BoolFrozen;
use crate::ir::events::attack::target_plan;
use crate::ir::history_turn::public::{banished_condition, damaged_plan};
use crate::ir::history_turn::{HistoryPlan, NumericHistoryPlan};
use crate::ir::observation::{self, Consumer, LeafKind, Shape};
use crate::ir::prevention;
use crate::ir::reveal_until as reveal_shape;
use crate::ir::shuffle as shuffle_shape;
use crate::ir::{
    Action, ActionPattern, Binding, Bool, BoolRead, Capture, CaptureRef, CaptureTime, Cardinality,
    ChoiceDomain, Control, CounterOperation, ExecutionRef, Expr, GrantedAbility, Holder,
    InstallationSubjects, Instruction, Int, IntOperation, IntRead, Located, LookOutcome,
    LookPurpose, MemberProjection, MoveDestination, Nat, NatRead, Node, ObjectOperand,
    ObjectReceipt, ObjectRef, OrderAnswer, OrderOutcome, OwnerZone, PlayerId, PlayerRef,
    PlayerRelation, PlayerSet, Position, Predicate, Program, ReceiptLocation, RecipientSet,
    Requirements, ResultMember, ResultMemberId, RuntimeObjectView, ScopeId, SelectionView,
    Selector, SnapshotId, SourceSpan, StepwiseMode, Visibility, ZoneKind,
};
use crate::ir::{
    CharacteristicPatch, DamageAmount, Effect, NatFrozen, NatOperation, NumericChange,
    ObjectProperty,
};
use crate::ir::{InstructionContext, NumericProperty, Stat};
use alloc::collections::BTreeSet;
use serde_json::json;

/// Printed information attached to a handle valid only with its decision token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderCard {
    /// Index in this occurrence's frozen domain; never a physical object identity.
    pub handle: u64,
    /// Catalogue identity shared by all copies of this printed card.
    pub card: String,
    /// Adopted rules name from the same catalogue.
    pub name: String,
    /// Public capacity choices must distinguish copies with different current states.
    pub object: Option<String>,
}

pub(super) fn card_packet(card: &OrderCard) -> serde_json::Value {
    let mut packet = json!({"handle":card.handle,"card":card.card,"name":card.name});
    if let Some(object) = &card.object {
        packet["object"] = json!(object);
    }
    packet
}

#[derive(Clone, Debug)]
pub(super) struct OrderWait {
    links: CandidateLinks,
    instruction: Box<Instruction>,
    cards: Vec<ObjectRef>,
    player: PlayerId,
    deck: Vec<String>,
}

pub(super) fn check_condition(condition: &Expr<Bool>, source: &SourceSpan) -> Result<()> {
    check_node(
        &Node::Capture {
            capture: Capture::Boolean {
                at: CaptureTime::AtResolution { scope: ScopeId(0) },
                value: condition.clone(),
                into: CaptureRef {
                    binding: Binding::new(0, ScopeId(0)),
                },
            },
        },
        source,
    )
}

fn mask_fixed_permissions(node: &mut Node) -> Result<()> {
    let Node::Instruction { instruction } = node else {
        return Ok(());
    };
    if phase_restrictions::projection(&instruction.action).is_some() {
        // The literal card kind does not grant permission to inspect any cards.
        instruction.action = Action::Draw {
            player: PlayerRef::Controller {},
            count: Expr::Literal(Int(0)),
            mode: StepwiseMode::Exact,
        };
        return Ok(());
    }
    if matches!(&instruction.action, Action::InstallEffect { effect, .. }
            if matches!(effect.as_ref(), Effect::Permission { action: ActionPattern::PlayAbility { .. }, .. }))
    {
        super::card::ability_restrictions::check_install(&instruction.action)?;
        if let Action::InstallEffect { effect, .. } = &mut instruction.action
            && let Effect::Permission {
                action: ActionPattern::PlayAbility { predicate },
                ..
            } = effect.as_mut()
        {
            // A checked literal exception grants no observation of an evolution card.
            predicate.except.clear();
        }
    }
    Ok(())
}

fn mask_public_prefix(node: &mut Node) -> Result<()> {
    if let Node::Instruction { instruction } = node
        && matches!(instruction.action, Action::RevealUntil { .. })
    {
        if reveal_shape::cost_filter(&instruction.action).is_none()
            || instruction.actor != (PlayerRef::Controller {})
            || instruction.context != InstructionContext::Effect
            || instruction.precondition.is_some()
        {
            return Err(unsupported("public reveal-until instruction"));
        }
        instruction.action = Action::Draw {
            player: PlayerRef::Controller {},
            count: Expr::Literal(Int(0)),
            mode: StepwiseMode::Exact,
        };
    }
    Ok(())
}

fn check_prefix_receipts(node: &Node, requirements: &Requirements) -> Result<()> {
    if requirements
        .required
        .iter()
        .any(|requirement| requirement.capability.code == "shape.ObjectReceipt.RevealUntil")
        && !matches!(node, Node::Instruction { instruction }
            if reveal_shape::receipt_action(&instruction.action)
                && instruction.actor == (PlayerRef::Controller {})
                && instruction.context == InstructionContext::Effect
                && instruction.precondition.is_none())
    {
        return Err(unsupported("closed reveal-until receipt consumption"));
    }
    Ok(())
}

fn mask_whole_return(node: &mut Node) {
    if let Node::Instruction { instruction } = node
        && shuffle_shape::whole_return(&instruction.action).is_some()
        && let Action::Move { objects, .. } = &mut instruction.action
    {
        *objects = Selector::Objects { objects: vec![] };
    }
}

pub(super) fn check_node(node: &Node, source: &SourceSpan) -> Result<()> {
    check_node_with_x(node, source, None)
}

#[expect(
    clippy::too_many_lines,
    reason = "The contextual private-read guard checks the complete local node."
)]
pub(super) fn check_node_with_x(
    node: &Node,
    source: &SourceSpan,
    x: Option<super::tokens::PaidX>,
) -> Result<()> {
    let private_spine = matches!(node, Node::Instruction { instruction }
        if matches!(instruction.action, Action::Order { .. }) || super::movement::observed_move(&instruction.action) || super::movement::revealed_move(&instruction.action) || super::movement::observed_banish(&instruction.action)
            || shuffle_shape::placement(&instruction.action) == Some(shuffle_shape::Placement::Bottom));
    // Control bodies are checked individually; their guards still need the same restriction.
    if let Node::Control { control } = node {
        if let Control::If { condition, .. } = control {
            return check_control_guard(condition, source);
        }
        return Ok(());
    }
    if let Node::Instruction { instruction } = node {
        let cards = match &instruction.action {
            Action::Order { cards, .. } => Some(cards),
            Action::Move { objects, .. } | Action::Banish { objects } if private_spine => {
                Some(objects)
            }
            _ => None,
        };
        // Private selectors are admitted only on the spine evaluated with observation authority.
        let mut leaves = Vec::new();
        if let Some(cards) = cards
            && !observation::visit(cards, Consumer::Order, &mut |leaf| {
                if leaf.public_order {
                    leaves.push(leaf.selector);
                }
            })
        {
            return Err(unsupported("order observation spine"));
        }
        for leaf in leaves {
            check_node(
                &Node::Capture {
                    capture: Capture::Objects {
                        at: CaptureTime::AtResolution { scope: ScopeId(0) },
                        value: leaf.clone(),
                        into: CaptureRef {
                            binding: Binding::new(0, ScopeId(0)),
                        },
                    },
                },
                source,
            )?;
        }
    }
    let mut inspected = node.clone();
    mask_whole_return(&mut inspected);
    mask_prevention(&mut inspected)?;
    mask_stand_subjects(&mut inspected)?;
    mask_fixed_permissions(&mut inspected)?;
    mask_discard(&mut inspected)?;
    mask_player_cost_filter(&mut inspected)?;
    super::random_sample::mask(&mut inspected)?;
    super::reveal::mask_entry(&mut inspected)?;
    if let Node::Instruction { instruction } = &mut inspected
        && let Action::Reveal { objects } = &instruction.action
    {
        super::reveal::check_objects(objects)?;
        // Only the reveal operand has authority to read this private whole hand.
        instruction.action = Action::Draw {
            player: PlayerRef::Controller {},
            count: Expr::Literal(Int(0)),
            mode: StepwiseMode::Exact,
        };
    }
    mask_public_prefix(&mut inspected)?;
    mask_entry_origin(&mut inspected)?;
    mask_public_selectors(&mut inspected)?;
    super::tokens::mask_operands(&mut inspected, x);
    mask_kind_patch(&mut inspected)?;
    mask_granted_definitions(&mut inspected);
    if let Node::Instruction { instruction } = &mut inspected
        && instruction.context == InstructionContext::Effect
        && super::card::hand_payment::source_to_ex(&instruction.action)
        && let Action::Move { objects, .. } = &mut instruction.action
    {
        // The checked hand selector names only the activating source, never another hand card.
        *objects = Selector::Objects {
            objects: vec![ObjectOperand::SourceHolder {}],
        };
    }

    if let Node::Instruction { instruction } = &mut inspected
        && (super::movement::deck_top(&instruction.action).is_some()
            || super::movement::declared_deck_banish(&instruction.action).is_some())
        && let Action::Move { objects, .. } | Action::Banish { objects } = &mut instruction.action
    {
        // Only this checked slice is authorized; instruction metadata keeps its private-read guard.
        *objects = Selector::Objects { objects: vec![] };
    }
    if let Node::Instruction { instruction } = &mut inspected
        && let Action::Destroy { objects: selector }
        | Action::Banish { objects: selector }
        | Action::Move {
            objects: selector, ..
        }
        | Action::Posture {
            objects: selector, ..
        }
        | Action::FlipDown { objects: selector }
        | Action::Modify {
            subjects: selector, ..
        }
        | Action::Grant {
            subjects: selector, ..
        } = &mut instruction.action
    {
        mask_public_predicate(selector);
    }
    if let Node::Instruction { instruction } = &mut inspected
        && (super::movement::cemetery_ex_move(&instruction.action)
            || super::movement::observed_move(&instruction.action)
            || super::movement::observed_banish(&instruction.action)
            || super::movement::revealed_move(&instruction.action)
            || matches!(&instruction.action, Action::Move { movement, .. } if super::movement::field_move(movement) || movement.to == (MoveDestination::Owners { zone: OwnerZone::Hand })))
    {
        super::movement::check_action(&instruction.action)?;
        if let Action::Move { movement, .. } = &mut instruction.action {
            // This closed destination does not authorize Shared destinations in any other context.
            movement.to = MoveDestination::Owners {
                zone: OwnerZone::Cemetery,
            };
        }
    }
    if let Node::Instruction { instruction } = &mut inspected
        && let Action::Search { player, .. } = &instruction.action
    {
        super::search::check_action(&instruction.action)?;
        // The private grammar covers only Search's action, never its source or instruction metadata.
        instruction.action = Action::Draw {
            player: player.clone(),
            count: Expr::Literal(Int(0)),
            mode: StepwiseMode::Exact,
        };
    }
    if let Node::Instruction { instruction } = &mut inspected
        && let Action::Look { zone, .. } = &mut instruction.action
    {
        // Only the declared Look zone is authorized, never another Deck read in its count.
        zone.kind = ZoneKind::Field;
    }
    let requirements = Requirements::derive_program(&Located {
        node: Program {
            scope: ScopeId(0),
            steps: vec![Located {
                node: inspected,
                source: source.clone(),
            }],
        },
        source: source.clone(),
    });
    check_prefix_receipts(node, &requirements)?;
    check_private_requirements(&requirements, private_spine)?;
    if let Node::Instruction { instruction } = node {
        match &instruction.action {
            // Only an audience of exactly the chooser has an admitted projection contract.
            Action::Order {
                visibility,
                chooser,
                ..
            } if !matches!(visibility, Visibility::Only { players }
                if players.relation == PlayerRelation::SelfPlayer && players.relative_to == *chooser) =>
            {
                return Err(unsupported("order audience other than the chooser"));
            }
            Action::Look { zone, mode, .. }
                if zone.kind != ZoneKind::Deck || *mode != StepwiseMode::Exact =>
            {
                return Err(unsupported("look zone or stepwise mode"));
            }
            Action::Order { destinations, .. } if !matches!(destinations.as_slice(), [placement] if matches!(placement.position, Position::Top {} | Position::Bottom {})) =>
            {
                return Err(unsupported("order placement"));
            }
            _ => {}
        }
    }
    Ok(())
}

fn mask_player_cost_filter(inspected: &mut Node) -> Result<()> {
    if let Node::Instruction { instruction } = inspected
        && matches!(
            &instruction.action,
            Action::InstallEffect {
                subjects: InstallationSubjects::Players { .. },
                effect,
                ..
            } if matches!(effect.as_ref(), Effect::CostModifier { .. })
        )
    {
        super::card::other_costs::check_install(&instruction.action)?;
        if let Action::InstallEffect { effect, .. } = &mut instruction.action
            && let Effect::CostModifier { subjects, .. } = effect.as_mut()
        {
            // This checked filter reads only the played card, never enumerates a private zone.
            *subjects = Selector::Objects { objects: vec![] };
        }
    }
    Ok(())
}

fn mask_kind_patch(inspected: &mut Node) -> Result<()> {
    if let Node::Instruction { instruction } = inspected
        && matches!(
            instruction.action,
            Action::Modify {
                patch: CharacteristicPatch::SetKind { .. },
                ..
            }
        )
    {
        super::kind_change::check_action(&instruction.action)?;
        if let Action::Modify { patch, .. } = &mut instruction.action {
            // A fixed public patch is not a selector that enumerates private amulets.
            *patch = CharacteristicPatch::Numeric {
                stat: Stat::Attack,
                change: NumericChange::Add {
                    amount: Expr::Literal(Int(0)),
                },
            };
        }
    }
    Ok(())
}

fn mask_granted_definitions(inspected: &mut Node) {
    if let Node::Instruction { instruction } = inspected
        && let Action::Grant { abilities, .. } = &mut instruction.action
    {
        // Granted bodies have their own checked target and observation authority.
        abilities.retain(|ability| matches!(ability, GrantedAbility::Keyword { .. }));
    }
}

fn mask_prevention(inspected: &mut Node) -> Result<()> {
    if let Node::Instruction { instruction } = inspected {
        let closed = matches!(&instruction.action,
            Action::InstallEffect { effect, .. } if prevention::projection(effect).is_some());
        super::card::prevention::mask_pattern(&mut instruction.action, &instruction.source)?;
        if closed
            && let Action::InstallEffect {
                subjects: InstallationSubjects::Objects { objects, .. },
                ..
            } = &mut instruction.action
        {
            mask_public_predicate(objects);
        }
    }
    Ok(())
}

fn check_control_guard(condition: &Expr<Bool>, source: &SourceSpan) -> Result<()> {
    if banished_condition(condition).is_some()
        || matches!(condition, Expr::Frozen(read)
            if matches!(read.as_ref(), BoolFrozen::EntryAdditionalMaterial { .. }))
    {
        Ok(())
    } else {
        check_condition(condition, source)
    }
}

fn check_private_requirements(requirements: &Requirements, private_spine: bool) -> Result<()> {
    for requirement in &requirements.required {
        let code = requirement.capability.code;
        // Only a validated receipt predicate may erase its local snapshot capabilities.
        if matches!(
            code,
            "shape.NatOperation.ReceiptCount"
                | "read.receipt.member-count"
                | "shape.Predicate.ReceiptAny"
                | "read.receipt.member-any"
                | "shape.ObjectView.Snapshot"
                | "reference.snapshot"
                | "shape.IntOperation.Sum"
                | "value.aggregate.sum"
                | "shape.IntOperation.Extremum"
                | "value.aggregate.extremum"
                | "shape.Selector.Extremum"
                | "selector.extremum"
        ) || (!private_spine
            && matches!(
                code,
                "shape.ObjectReceipt.Look" | "shape.MovementReceipt.Order"
            ))
            || (matches!(code, "internal.ZoneKind.Deck" | "internal.ZoneKind.Hand")
                && !super::source::count_zone(requirements, requirement))
            || (super::search::private_requirement(code)
                && !super::source::source_original(requirements, requirement)
                && !super::source::count_zone(requirements, requirement)
                && !super::history_turn::discard_trait_requirement(requirements, requirement))
        {
            return Err(unsupported(
                "private observation outside an authorized selector spine",
            ));
        }
    }
    Ok(())
}

fn mask_public_selectors(inspected: &mut Node) -> Result<()> {
    match inspected {
        Node::Capture {
            capture: Capture::Boolean { value, .. },
        } => mask_public_condition(value),
        Node::Capture {
            capture: Capture::Integer { value, .. },
        } => mask_public_number(value),
        Node::Instruction { instruction } => match &mut instruction.action {
            Action::Destroy { objects } => {
                if damaged_plan(objects).is_some() {
                    *objects = Selector::Objects { objects: vec![] };
                } else {
                    mask_public_predicate(objects);
                }
            }
            Action::Draw { count: amount, .. } | Action::Resource { amount, .. } => {
                mask_public_number(amount);
            }
            // A by_kind follower is the one member of a public recipient choice; well-formedness
            // checked that access, so the bound operand reads no private zone.
            Action::Modify {
                subjects: Selector::Objects { objects },
                ..
            } if matches!(objects.as_slice(), [ObjectOperand::Bound { .. }]) => {
                *objects = vec![ObjectOperand::SourceHolder {}];
            }
            Action::Counter {
                holder: Holder::Object { object },
                amount,
                operation,
                ..
            } => {
                let bound = if let ObjectOperand::Bound { binding } = object {
                    Some(*binding)
                } else {
                    None
                };
                if matches!(object, ObjectOperand::Bound { .. }) {
                    // The checked holder binding does not authorize the amount's reads.
                    *object = ObjectOperand::SourceHolder {};
                }
                if matches!(
                    operation,
                    CounterOperation::Add {} | CounterOperation::Remove {}
                ) {
                    mask_counter_natural(amount, bound);
                }
            }
            Action::Damage {
                amount, recipients, ..
            } => {
                if let DamageAmount::Uniform { amount } = amount {
                    mask_public_number(amount);
                }
                mask_public_recipients(recipients);
            }
            Action::InstallEffect {
                subjects: InstallationSubjects::Objects { objects, .. },
                effect,
                ..
            } if matches!(effect.as_ref(), Effect::CostModifier { .. }) => {
                // Only checked public predicates are masked; Play's MoveAfter remains unchanged.
                mask_public_predicate(objects);
            }
            Action::Life { change, .. } => mask_public_number_change(change),
            Action::Modify {
                subjects, patch, ..
            } => {
                mask_numeric_union(subjects)?;
                mask_public_number_patch(patch);
            }
            Action::Move {
                objects: Selector::Union { sets },
                movement,
                ..
            } if movement.to
                == (MoveDestination::Owners {
                    zone: OwnerZone::Hand,
                })
                && public_field_ex_union(sets) =>
            {
                mask_checked_public_union(sets)?;
            }
            _ => {}
        },
        _ => {}
    }
    if let Node::Decision { decision } = inspected
        && matches!(
            decision.domain,
            ChoiceDomain::Objects { .. } | ChoiceDomain::Recipients { .. }
        )
    {
        super::card::selection::check_resolution(decision)?;
        // This checked public domain does not authorize private reads in decision metadata.
        decision.domain = ChoiceDomain::Integer {
            cardinality: Cardinality {
                minimum: Nat(0),
                maximum: Some(Nat(0)),
            },
            binding: Binding::new(0, ScopeId(0)),
        };
    }
    Ok(())
}

fn mask_public_number_change(change: &mut NumericChange) {
    if let NumericChange::Add { amount } | NumericChange::Set { amount } = change {
        mask_public_number(amount);
    }
}

pub(super) fn public_field_ex_union(sets: &[Selector]) -> bool {
    matches!(sets, [first, second] if matches!(
        (current_public_zone(first), current_public_zone(second)),
        (Some((ZoneKind::Field, left)), Some((ZoneKind::Ex, right)))
            | (Some((ZoneKind::Ex, left)), Some((ZoneKind::Field, right))) if left == right
    ))
}

fn current_public_zone(selector: &Selector) -> Option<(ZoneKind, &PlayerSet)> {
    let selector = match selector {
        Selector::Difference { input, except }
            if matches!(except.as_ref(), Selector::Objects { objects }
                if objects == &[ObjectOperand::SourceHolder {}]) =>
        {
            input.as_ref()
        }
        _ => selector,
    };
    match selector {
        Selector::Zone {
            zone,
            players,
            view: SelectionView::Current {},
            ..
        } => Some((*zone, players)),
        _ => None,
    }
}

fn mask_numeric_union(selector: &mut Selector) -> Result<()> {
    let Selector::Union { sets } = selector else {
        return Ok(());
    };
    if sets.len() != 2
        || !sets.iter().all(|set| matches!(set, Selector::Zone {
            zone: ZoneKind::Field | ZoneKind::Ex,
            view: SelectionView::Current {},
            players, ..
        } if players.relative_to == (PlayerRef::Controller {}) && players.relation == PlayerRelation::SelfPlayer))
        || !sets.iter().any(|set| matches!(set, Selector::Zone { zone: ZoneKind::Field, .. }))
        || !sets.iter().any(|set| matches!(set, Selector::Zone { zone: ZoneKind::Ex, .. }))
    {
        return Ok(());
    }
    mask_checked_public_union(sets)
}

fn mask_checked_public_union(sets: &mut [Selector]) -> Result<()> {
    for set in sets.iter() {
        super::card::selection::public_zone_selector(set)?;
    }
    // Each checked public leaf keeps its own candidate binding; the original node is unchanged.
    for set in sets {
        mask_public_predicate(set);
    }
    Ok(())
}

fn mask_public_number_patch(patch: &mut CharacteristicPatch) {
    match patch {
        CharacteristicPatch::Numeric { change, .. } => mask_public_number_change(change),
        CharacteristicPatch::Combined { patches } => {
            for component in patches {
                mask_public_number_patch(component);
            }
        }
        _ => {}
    }
}

fn mask_public_condition(condition: &mut Expr<Bool>) {
    if matches!(condition, Expr::Live(read) if matches!(read.as_ref(), BoolRead::CardPlayOrigin { zone: ZoneKind::Hand | ZoneKind::Ex, execution: ExecutionRef::Current {} }))
    {
        *condition = Expr::Literal(Bool(false));
        return;
    }
    if let Expr::Compute(operation) = condition {
        match operation.as_mut() {
            Predicate::PostureEquals { .. } => {
                *condition = super::source::mask_holder_posture(condition);
            }
            Predicate::Exists { objects } => mask_public_predicate(objects),
            Predicate::ReceiptAny {
                receipt,
                projection,
                member,
                predicate,
            } if super::receipt_counts::check(receipt, *projection, *member, predicate).is_ok() => {
                *condition = Expr::Literal(Bool(false));
            }
            Predicate::CompareInt { left, right, .. } => {
                mask_public_number(left);
                mask_public_number(right);
            }
            Predicate::And { predicates } | Predicate::Or { predicates } => {
                for predicate in predicates {
                    mask_public_condition(predicate);
                }
            }
            Predicate::Not { predicate } => mask_public_condition(predicate),
            _ => {}
        }
    }
}

fn mask_public_number(number: &mut Expr<Int>) {
    if let Expr::Compute(operation) = number
        && let IntOperation::FromNat {
            value: Expr::Compute(natural),
        } = operation.as_ref()
        && let NatOperation::ReceiptCount {
            receipt: receipt @ ObjectReceipt::Fusion { .. },
            projection,
            member,
            predicate,
        } = natural.as_ref()
        && super::receipt_counts::check(receipt, *projection, *member, predicate).is_ok()
    {
        *number = Expr::Literal(Int(0));
        return;
    }
    if matches!(number, Expr::Live(read) if matches!(read.as_ref(), IntRead::HistorySum { query } if NumericHistoryPlan::compile(query).is_some()))
    {
        *number = Expr::Literal(Int(0));
        return;
    }

    // A chosen public field follower's live stat (BP17-090) is as public as the attack target's.
    if matches!(number, Expr::Compute(operation) if matches!(operation.as_ref(), IntOperation::Sum { objects, property: NumericProperty::Attack | NumericProperty::Life } if target_plan(objects).is_some() || matches!(objects, Selector::Bound { .. })))
        || matches!(number, Expr::Compute(operation) if matches!(operation.as_ref(), IntOperation::Sum { objects: Selector::Bound { .. }, property: NumericProperty::OriginalCost }))
    {
        *number = Expr::Literal(Int(0));
        return;
    }
    if let Expr::Compute(operation) = number {
        match operation.as_mut() {
            IntOperation::FromNat { value } => mask_public_natural(value),
            IntOperation::Sum { objects, property }
            | IntOperation::Extremum {
                objects, property, ..
            } if super::aggregates::check(objects, *property).is_ok() => {
                *number = Expr::Literal(Int(0));
            }
            IntOperation::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                mask_public_condition(condition);
                mask_public_number(then_value);
                mask_public_number(else_value);
            }
            IntOperation::Arithmetic { arguments, .. } => {
                for argument in arguments {
                    mask_public_number(argument);
                }
            }
            _ => {}
        }
    }
}

fn mask_public_natural(value: &mut Expr<Nat>) {
    if matches!(value, Expr::Frozen(frozen) if matches!(frozen.as_ref(), NatFrozen::DiceValue { .. }))
    {
        *value = Expr::Literal(Nat(0));
        return;
    }
    if matches!(value, Expr::Live(read) if matches!(read.as_ref(), NatRead::HistoryCount { query, .. } if matches!(HistoryPlan::compile(query), Some(HistoryPlan::Subject { .. } | HistoryPlan::Life(_) | HistoryPlan::PlayedFiltered { .. } | HistoryPlan::Dice(_) | HistoryPlan::QuickActivation { .. }))))
    {
        *value = Expr::Literal(Nat(0));
        return;
    }
    let selector = match value {
        Expr::Live(read) => match read.as_mut() {
            NatRead::ZoneCount { selector } => selector,
            _ => return,
        },
        Expr::Compute(operation) => match operation.as_mut() {
            NatOperation::DistinctCount {
                objects,
                property: ObjectProperty::Names | ObjectProperty::Cost,
            } => objects,
            _ => return,
        },
        _ => return,
    };
    if super::card::selection::public_zone_selector(selector).is_ok() {
        // These reads observe only the grammar checked by the public-zone authority.
        *value = Expr::Literal(Nat(0));
    }
}

fn mask_public_recipients(recipients: &mut RecipientSet) {
    match recipients {
        RecipientSet::Objects { objects } => mask_public_predicate(objects),
        RecipientSet::Union { sets } => {
            for set in sets {
                mask_public_recipients(set);
            }
        }
        _ => {}
    }
}

fn mask_stand_subjects(node: &mut Node) -> Result<()> {
    if let Node::Instruction { instruction } = node
        && matches!(&instruction.action, Action::InstallEffect { effect, .. }
            if matches!(effect.as_ref(), Effect::Permission { action: ActionPattern::Stand { .. }, .. }))
    {
        super::posture::check_install(&instruction.action)?;
        if let Action::InstallEffect {
            subjects: InstallationSubjects::Objects { objects, .. },
            ..
        } = &mut instruction.action
            && super::card::selection::field_selector(objects).is_ok()
        {
            // The checked lock reuses the public field predicate authority for its subjects.
            mask_public_predicate(objects);
        }
    }
    Ok(())
}

fn mask_public_predicate(selector: &mut Selector) {
    if target_plan(selector).is_some() || play_restrictions::source_zone_query(selector).is_some() {
        *selector = Selector::Objects { objects: vec![] };
        return;
    }
    match selector {
        Selector::Extremum {
            input, property, ..
        } if super::aggregates::check(input, *property).is_ok() => {
            *selector = Selector::Objects { objects: vec![] };
        }
        Selector::Difference { input, except }
            if matches!(except.as_ref(), Selector::Objects { objects }
                if matches!(objects.as_slice(), [ObjectOperand::SourceHolder {}]))
                || matches!(except.as_ref(), Selector::Bound { .. }) =>
        {
            mask_public_predicate(input);
        }
        selector if super::card::selection::public_zone_selector(selector).is_ok() => {
            // Only this checked grammar is evaluated per object by the public-zone authority.
            if let Selector::Zone { predicate, .. } | Selector::Filter { predicate, .. } = selector
            {
                **predicate = Expr::Literal(Bool(true));
            }
        }
        _ => {}
    }
}

impl Game {
    pub(super) fn internal_look(
        &mut self,
        execution: &mut Execution,
        instruction: &Instruction,
    ) -> Result<()> {
        let Action::Look {
            viewer,
            zone,
            count,
            purpose,
            ..
        } = &instruction.action
        else {
            return Err(unsupported("look action"));
        };
        let viewer = execution.player(self, viewer)?;
        let player = execution.player(self, &zone.player)?;
        if viewer != player {
            return Err(unsupported("foreign-owner private look"));
        }
        let seat = seat_name(player)?;
        let count = usize::try_from(execution.natural(self, count)?.0).map_err(invalid)?;
        let deck = self.internal_known_deck(seat)?;
        let ids = deck
            .get(..count.min(deck.len()))
            .ok_or_else(|| invalid("look prefix"))?;
        let mut looked = Vec::new();
        self.learn_members(seat, ids, true)?;
        for id in ids {
            let object = execution.reference(self, id)?;
            looked.push(RuntimeObjectView {
                object,
                snapshot: SnapshotId(self.state.ir_epoch.value()),
            });
        }
        execution.player_receipt_links.insert(
            instruction.receipt,
            CandidateLinks::capture(self, execution, looked.iter().map(|member| member.object))?,
        );
        execution.look_viewers.insert(instruction.receipt, viewer);
        execution.receipts.insert(
            instruction.receipt,
            InstructionOutcome::Look(LookOutcome { looked }),
        );
        if *purpose == LookPurpose::Private {
            let viewer = super::fact_log::viewer(viewer).ok_or_else(|| invalid("look viewer"))?;
            execution.record_notice(self, &[viewer], super::NoticeKind::Look, ids)?;
        }
        Ok(())
    }

    pub(super) fn internal_order(
        &mut self,
        execution: &mut Execution,
        instruction: Box<Instruction>,
    ) -> Result<()> {
        let Action::Order {
            decision,
            cards,
            destinations,
            chooser,
            visibility,
        } = &instruction.action
        else {
            return Err(unsupported("order action"));
        };
        let [placement] = destinations.as_slice() else {
            return Err(unsupported("multiple order placements"));
        };
        if placement.cards != *cards
            || placement.zone
                != (MoveDestination::Owners {
                    zone: OwnerZone::Deck,
                })
        {
            return Err(unsupported("order domain or destination"));
        }
        let player = execution.player(self, chooser)?;
        let Visibility::Only { players } = visibility else {
            return Err(unsupported("public order audience"));
        };
        if execution.players(self, players)? != vec![player] {
            return Err(unsupported("order audience"));
        }
        let source_selector = cards.clone();
        let cards = execution.observed_objects(self, cards, player, Consumer::Order)?;
        let mut unique = BTreeSet::new();
        let seat = seat_name(player)?;
        let deck = self.internal_known_deck(seat)?;
        let mut domain = Vec::new();
        for (index, &card) in cards.iter().enumerate() {
            if !unique.insert((card.id, card.generation)) {
                return Err(invalid("duplicate order domain"));
            }
            let id = execution.object_id(card)?;
            let current = self.object(id)?;
            if current.generation != card.generation.0
                || current.zone != "deck"
                || current.owner != seat
                || current.controller != seat
                || !deck.iter().any(|member| member == id)
            {
                return Err(unsupported(
                    "order requires current generations in the chooser's deck",
                ));
            }
            if !self
                .state
                .knowledge
                .get(seat)
                .is_some_and(|knowledge| knowledge.knows_location(&self.state.objects, id))
            {
                return Err(unsupported(
                    "private order requires current observation evidence",
                ));
            }
            domain.push(OrderCard {
                handle: u64::try_from(index).map_err(invalid)?,
                card: current.card.clone(),
                name: self.card_name(id)?,
                object: None,
            });
        }
        let decision = *decision;
        let wait = OrderWait {
            links: CandidateLinks::for_selectors(
                self,
                execution,
                cards.iter().copied(),
                [&source_selector],
            )?,
            instruction,
            cards,
            player,
            deck,
        };
        if domain.is_empty() {
            return self.internal_order_answer(execution, &wait, Vec::new());
        }
        self.internal_wait(
            execution,
            decision,
            player,
            InputDomain::Order(domain),
            Wait::Order(wait),
        )
    }

    pub(super) fn internal_order_answer(
        &mut self,
        execution: &mut Execution,
        wait: &OrderWait,
        ordered: Vec<ObjectRef>,
    ) -> Result<()> {
        let seat = seat_name(wait.player)?;
        if self.internal_known_deck(seat)? != wait.deck {
            return Err(invalid("order snapshot changed"));
        }
        let ids = ordered
            .iter()
            .map(|&object| {
                let id = execution.object_id(object)?;
                if self.object(id)?.generation != object.generation.0 {
                    return Err(invalid("stale order generation"));
                }
                Ok(id.to_owned())
            })
            .collect::<Result<Vec<_>>>()?;
        let Action::Order { destinations, .. } = &wait.instruction.action else {
            return Err(unsupported("order continuation"));
        };
        let [placement] = destinations.as_slice() else {
            return Err(unsupported("order continuation placement"));
        };
        self.internal_reorder_deck(seat, &wait.deck, &ids, placement.position)?;
        if let [member] = ordered.as_slice()
            && execution.reveals_top_placement(wait.instruction.receipt, *member)
        {
            execution.record_notice(
                self,
                &[Viewer::P1, Viewer::P2],
                super::NoticeKind::DeckTop,
                &ids,
            )?;
        }
        let snapshot = SnapshotId(self.state.ir_epoch.value());
        let successful = ordered
            .into_iter()
            .enumerate()
            .map(|(index, object)| {
                Ok(ResultMember {
                    id: ResultMemberId(u64::try_from(index).map_err(invalid)?),
                    before: Some(RuntimeObjectView { object, snapshot }),
                    after: Some(RuntimeObjectView { object, snapshot }),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        execution.receipts.insert(
            wait.instruction.receipt,
            InstructionOutcome::Order(OrderOutcome {
                successful,
                moves: Vec::new(),
            }),
        );
        Ok(())
    }

    pub(super) fn internal_reorder_deck(
        &mut self,
        seat: &str,
        original: &[String],
        reordered: &[String],
        position: Position,
    ) -> Result<()> {
        let unique = reordered.iter().collect::<BTreeSet<_>>();
        if unique.len() != reordered.len() || reordered.iter().any(|id| !original.contains(id)) {
            return Err(invalid("deck placement is not a unique subset"));
        }
        if self.internal_known_deck(seat)? != original {
            return Err(invalid("deck placement snapshot changed"));
        }
        let mut remaining = original
            .iter()
            .filter(|id| !reordered.contains(id))
            .cloned()
            .collect::<Vec<_>>();
        let deck = match position {
            Position::Top {} => reordered
                .iter()
                .cloned()
                .chain(remaining)
                .collect::<Vec<_>>(),
            Position::Bottom {} => {
                remaining.extend_from_slice(reordered);
                remaining
            }
            Position::Index { .. } => return Err(unsupported("indexed order")),
        };
        let deck = deck
            .iter()
            .map(|id| Member::placed(&self.state.objects, id))
            .collect();
        *self.zone_mut(seat, Zone::Deck)? = deck;
        // Neither an explicit order nor a random bottom segment leaves reusable position knowledge.
        if !reordered.is_empty() {
            let state = &mut *self.state;
            for (viewer, knowledge) in state.knowledge.iter_mut() {
                let revoked = if viewer.name() == seat {
                    reordered
                } else {
                    original
                };
                for id in revoked {
                    knowledge.forget_location(&state.objects, id);
                }
            }
        }
        Ok(())
    }

    pub(super) fn internal_known_deck(&self, seat: &str) -> Result<Vec<String>> {
        self.zone(seat, "deck")
            .iter()
            .map(|value| {
                value
                    .id()
                    .map(str::to_owned)
                    .ok_or_else(|| unsupported("anonymous deck members"))
            })
            .collect()
    }
}

impl Execution {
    pub(super) fn observed_objects(
        &self,
        game: &Game,
        selector: &Selector,
        actor: PlayerId,
        consumer: Consumer,
    ) -> Result<Vec<ObjectRef>> {
        self.observed_members(
            game,
            selector,
            actor,
            consumer,
            observation::Position::Input,
        )
    }

    fn observed_members(
        &self,
        game: &Game,
        selector: &Selector,
        actor: PlayerId,
        consumer: Consumer,
        position: observation::Position,
    ) -> Result<Vec<ObjectRef>> {
        match observation::classify(selector, consumer, position) {
            Some(Shape::Leaf(leaf)) if leaf.public_order => self.objects(game, leaf.selector),
            Some(Shape::Leaf(leaf)) => match leaf.kind {
                LeafKind::Look(receipt) => {
                    let ReceiptLocation::Local { id } = receipt.location() else {
                        return Err(unsupported("iteration look receipt"));
                    };
                    if self.look_viewers.get(id) != Some(&actor) {
                        return Err(unsupported("private look audience"));
                    }
                    let Some(InstructionOutcome::Look(outcome)) = self.receipts.get(id) else {
                        return Err(invalid("missing look receipt"));
                    };
                    Ok(outcome.looked.iter().map(|member| member.object).collect())
                }
                LeafKind::MovementBefore(receipt) => self.movement_before(receipt),
                LeafKind::RevealUntil {
                    receipt,
                    members,
                    projection: MemberProjection::Before,
                } => self.revealed_objects(receipt, members),
                LeafKind::RevealUntil { .. } => Err(crate::EngineFailure::Invariant(
                    "admission excluded reveal-until projection".into(),
                )),
                LeafKind::Public => Err(crate::EngineFailure::Invariant(
                    "nonpublic observation leaf used the Order public reader".into(),
                )),
            },
            Some(Shape::Difference { input, except }) => {
                let input = self.observed_members(game, input, actor, consumer, position)?;
                let except = self.observed_members(
                    game,
                    except,
                    actor,
                    consumer,
                    observation::Position::Except,
                )?;
                Ok(input
                    .into_iter()
                    .filter(|object| !except.contains(object))
                    .collect())
            }
            Some(Shape::Union(sets)) => {
                let mut seen = BTreeSet::new();
                let mut result = Vec::new();
                for set in sets {
                    for object in self.observed_members(game, set, actor, consumer, position)? {
                        if seen.insert((object.id, object.generation)) {
                            result.push(object);
                        }
                    }
                }
                Ok(result)
            }
            None => Err(crate::EngineFailure::Invariant(
                "admission excluded observation consumer shape".into(),
            )),
        }
    }
}

impl OrderWait {
    pub(in crate::game::internal) fn player_question(
        &self,
        game: &Game,
        actor: Viewer,
        cards: &[OrderCard],
    ) -> Result<OrderQuestion> {
        let Action::Order { destinations, .. } = &self.instruction.action else {
            return Err(invalid("missing frozen order placement"));
        };
        let [placement] = destinations.as_slice() else {
            return Err(invalid("incomplete frozen order placement"));
        };
        // Preparation already guarantees this placement; reaching this defense means a broken Wait.
        if placement.zone
            != (MoveDestination::Owners {
                zone: OwnerZone::Deck,
            })
        {
            return Err(unsupported("non-deck order placement"));
        }
        Ok(OrderQuestion {
            cards: game.player_cards(
                actor,
                cards,
                &self.cards.iter().copied().map(Some).collect::<Vec<_>>(),
                &self.links,
            )?,
            // The native reorder procedure reads both top and bottom segments from top to bottom.
            direction: OrderDirection::TopDown,
            // Preparation checked every card owner against this exact receiving deck.
            destination: SelectionDestination {
                player: viewer(seat_name(self.player)?)?,
                zone: ObservedZone::Deck,
            },
            position: placement.position,
        })
    }

    pub(super) fn validate(&self, handles: &[u64]) -> Result<Vec<ObjectRef>> {
        let ordered = handles
            .iter()
            .map(|&handle| {
                self.cards
                    .get(usize::try_from(handle).map_err(invalid)?)
                    .copied()
                    .ok_or_else(|| invalid("foreign order handle"))
            })
            .collect::<Result<Vec<_>>>()?;
        if !(OrderAnswer {
            cards: ordered.clone(),
        })
        .matches_domain(&self.cards)
        {
            return Err(invalid("order answer is not a full permutation"));
        }
        Ok(ordered)
    }
}

fn mask_discard(inspected: &mut Node) -> Result<()> {
    if let Node::Instruction { instruction } = inspected
        && matches!(instruction.action, Action::Discard { .. })
    {
        super::discard::check_action(&instruction.action)?;
        // The complete private discard is checked; its instruction metadata is still inspected.
        instruction.action = Action::Draw {
            player: PlayerRef::Controller {},
            count: Expr::Literal(Int(0)),
            mode: StepwiseMode::Exact,
        };
    }
    Ok(())
}

fn mask_entry_origin(inspected: &mut Node) -> Result<()> {
    if let Node::Capture {
        capture: Capture::Boolean { value, .. },
    } = inspected
    {
        super::card::triggers::event_operand::mask_condition(value, None);
        mask_field_entry(value)?;
    }
    Ok(())
}

fn mask_field_entry(value: &mut Expr<Bool>) -> Result<()> {
    match value {
        Expr::Live(read) => match read.as_ref() {
            BoolRead::FieldEntryOrigin { object, zone } => {
                if *object != (ObjectOperand::SourceHolder {}) || *zone != ZoneKind::Cemetery {
                    return Err(unsupported("holder field entry origin"));
                }
                *value = Expr::Literal(Bool(false));
            }
            BoolRead::FieldEntryMethod { object, .. } => {
                if *object != (ObjectOperand::SourceHolder {}) {
                    return Err(unsupported("holder field entry method"));
                }
                *value = Expr::Literal(Bool(false));
            }
            _ => {}
        },
        Expr::Compute(predicate) => match predicate.as_mut() {
            Predicate::Not { predicate } => mask_field_entry(predicate)?,
            Predicate::And { predicates } | Predicate::Or { predicates } => {
                for child in predicates {
                    mask_field_entry(child)?;
                }
            }
            _ => {}
        },
        _ => {}
    }
    Ok(())
}

// Counter's natural boundary composes the existing public leaf authorities.
fn mask_counter_natural(value: &mut Expr<Nat>, bound: Option<Binding<ObjectRef>>) {
    if matches!(value, Expr::Live(read) if matches!(read.as_ref(), NatRead::Counter {
        holder: Holder::Object { object: ObjectOperand::Bound { binding } }, ..
    } if Some(*binding) == bound))
    {
        // Only the already checked counter holder's binding grants this public read.
        *value = Expr::Literal(Nat(0));
        return;
    }
    if let Expr::Compute(operation) = value {
        match operation.as_mut() {
            NatOperation::CheckedInt { value: integer } => {
                mask_counter_number(integer, bound);
                return;
            }
            NatOperation::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                mask_counter_condition(condition, bound);
                mask_counter_natural(then_value, bound);
                mask_counter_natural(else_value, bound);
                return;
            }
            NatOperation::ReceiptCount {
                receipt: receipt @ ObjectReceipt::Fusion { .. },
                projection,
                member,
                predicate,
            } if super::receipt_counts::check(receipt, *projection, *member, predicate).is_ok() => {
                *value = Expr::Literal(Nat(0));
                return;
            }
            _ => {}
        }
    }
    mask_public_natural(value);
}

fn mask_counter_number(value: &mut Expr<Int>, bound: Option<Binding<ObjectRef>>) {
    if let Expr::Compute(operation) = value {
        match operation.as_mut() {
            IntOperation::FromNat { value: natural } => {
                mask_counter_natural(natural, bound);
                return;
            }
            IntOperation::Arithmetic { arguments, .. } => {
                for argument in arguments {
                    mask_counter_number(argument, bound);
                }
                return;
            }
            IntOperation::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                mask_counter_condition(condition, bound);
                mask_counter_number(then_value, bound);
                mask_counter_number(else_value, bound);
                return;
            }
            _ => {}
        }
    }
    mask_public_number(value);
}

fn mask_counter_condition(value: &mut Expr<Bool>, bound: Option<Binding<ObjectRef>>) {
    if let Expr::Compute(operation) = value {
        match operation.as_mut() {
            Predicate::CompareInt { left, right, .. } => {
                mask_counter_number(left, bound);
                mask_counter_number(right, bound);
                return;
            }
            Predicate::CompareNat { left, right, .. } => {
                mask_counter_natural(left, bound);
                mask_counter_natural(right, bound);
                return;
            }
            Predicate::And { predicates } | Predicate::Or { predicates } => {
                for predicate in predicates {
                    mask_counter_condition(predicate, bound);
                }
                return;
            }
            Predicate::Not { predicate } => {
                mask_counter_condition(predicate, bound);
                return;
            }
            _ => {}
        }
    }
    mask_public_condition(value);
}
