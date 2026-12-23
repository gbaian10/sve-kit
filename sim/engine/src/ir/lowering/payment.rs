use super::super::{
    CostSpec, CostStep, MoveDestination, MoveReason, MoveSpec, NumericChange, OwnerZone, PlaySpec,
    Position, Posture, Resource, ResourceOperation, Selector, SliceDirection, ZoneKind, ZoneRef,
};
use super::{
    AbilitySource, Action, BodyContext, Cardinality, Expr, Instruction, InstructionContext,
    InstructionId, Int, LoweringError, PlayerRef, ReceiptId, ast, numeric, unsupported,
};
use crate::ir::{Binding, TurnOperation};
use core::slice::from_ref;

pub(super) fn activated(
    context: &mut BodyContext<'_>,
    activation: &ast::Activate,
    source: &AbilitySource,
    path: &str,
) -> Result<PlaySpec, LoweringError> {
    match (&activation.cost, &activation.fusion) {
        (Some(cost), None) => lower(context, cost, source, path),
        (None, Some(_)) => super::fusion::lower(context, activation, source, path),
        _ => Err(unsupported(path)),
    }
}

pub(super) fn lower(
    context: &mut BodyContext<'_>,
    cost: &ast::Cost,
    source: &AbilitySource,
    path: &str,
) -> Result<PlaySpec, LoweringError> {
    let operations = match cost {
        ast::Cost::Short(operation) => from_ref(operation.as_ref()),
        ast::Cost::Ordered { steps } => steps.as_slice(),
    };
    lower_operations(context, operations, source, path, false)
}

pub(super) fn lower_one(
    context: &mut BodyContext<'_>,
    operation: &ast::CostOperation,
    source: &AbilitySource,
    path: &str,
) -> Result<PlaySpec, LoweringError> {
    // Top slices are ordinary head costs, without optional payment-result bindings.
    if matches!(
        operation,
        ast::CostOperation::Banish(ast::BanishMaterial::Top(_))
    ) {
        return Err(unsupported(path));
    }
    lower_operations(context, from_ref(operation), source, path, false)
}

pub(super) fn lower_additional(
    context: &mut BodyContext<'_>,
    cost: &ast::Cost,
    source: &AbilitySource,
    path: &str,
) -> Result<PlaySpec, LoweringError> {
    let operations = match cost {
        ast::Cost::Short(operation) => from_ref(operation.as_ref()),
        ast::Cost::Ordered { steps } => steps.as_slice(),
    };
    if operations.iter().any(|operation| {
        matches!(
            operation,
            ast::CostOperation::Banish(ast::BanishMaterial::Hand(_) | ast::BanishMaterial::Top(_))
                | ast::CostOperation::ToEx(ast::ExMaterial::Hand(_))
                | ast::CostOperation::ToDeckBottom(ast::BottomMaterial::Hand(_))
        )
    }) {
        return Err(unsupported(path));
    }
    if operations.iter().any(|operation| {
        matches!(
            operation,
            ast::CostOperation::Reveal(_) | ast::CostOperation::ToDeckBottom(_)
        )
    }) {
        return super::reveal_cost::lower(context, operations, source, path);
    }
    lower_operations(context, operations, source, path, true)
}

#[expect(
    clippy::too_many_lines,
    reason = "Ordered payment and material declarations share one cost boundary."
)]
fn lower_operations(
    context: &mut BodyContext<'_>,
    operations: &[ast::CostOperation],
    source: &AbilitySource,
    path: &str,
    multiple_materials: bool,
) -> Result<PlaySpec, LoweringError> {
    if operations
        .iter()
        .filter(|op| {
            matches!(
                op,
                ast::CostOperation::Discard(
                    ast::DiscardCost::Material(_) | ast::DiscardCost::Groups(_)
                ) | ast::CostOperation::Reveal(_)
                    | ast::CostOperation::Banish(ast::BanishMaterial::Hand(_))
                    | ast::CostOperation::ToEx(ast::ExMaterial::Hand(_))
                    | ast::CostOperation::ToDeckBottom(ast::BottomMaterial::Hand(_))
            )
        })
        .count()
        > 1
        || (operations
            .iter()
            .any(|op| matches!(op, ast::CostOperation::Discard(ast::DiscardCost::Groups(_))))
            && operations.iter().any(|op| {
                matches!(
                    op,
                    ast::CostOperation::Discard(ast::DiscardCost::Reference { .. })
                )
            }))
    {
        return Err(unsupported(path));
    }
    if operations
        .iter()
        .any(|op| matches!(op, ast::CostOperation::Reveal(_)))
        && operations.iter().any(|op| {
            !matches!(
                op,
                ast::CostOperation::Reveal(_)
                    | ast::CostOperation::Pp(_)
                    | ast::CostOperation::ActSelf(true)
            )
        })
    {
        return Err(unsupported(path));
    }
    let mut steps = Vec::new();
    let mut parameters = Vec::new();
    for operation in operations {
        let keyword = matches!(operation, ast::CostOperation::EarthRite(_))
            .then_some(super::KeywordId::EarthRite);
        let action = match operation {
            ast::CostOperation::FlipUp(material) | ast::CostOperation::FlipDown(material) => {
                let selected = Binding::new(context.allocator.id(path)?, context.scope);
                let (action, decision) = super::flip_cost::lower(
                    context.card_allocator,
                    selected,
                    material,
                    matches!(operation, ast::CostOperation::FlipUp(_)),
                    path,
                )?;
                parameters.push(decision);
                action
            }
            ast::CostOperation::SkipTurn(value) => {
                let ast::SelfPlayer::Controller = value.who;
                Action::ScheduleTurn {
                    player: PlayerRef::Controller {},
                    operation: TurnOperation::SkipNext {},
                    occurrence: Binding::new(context.allocator.id(path)?, context.scope),
                }
            }
            ast::CostOperation::EarthRite(amount) => {
                let (action, decision) = super::earth::cost(context, *amount, path)?;
                parameters.extend(decision);
                action
            }
            ast::CostOperation::ToDeck(material) => {
                if material.n == 0
                    || !matches!(material.sel.who, ast::Side::Controller)
                    || !matches!(material.sel.zone, ast::PublicZone::Cemetery)
                {
                    return Err(unsupported(path));
                }
                let count = super::Nat(material.n);
                let (objects, decision) = super::material::choice(
                    context.card_allocator,
                    &mut context.allocator,
                    context.scope,
                    &material.sel,
                    Cardinality {
                        minimum: count,
                        maximum: Some(count),
                    },
                    path,
                )?;
                parameters.push(decision);
                Action::Move {
                    objects,
                    movement: MoveSpec {
                        to: MoveDestination::Owners {
                            zone: OwnerZone::Deck,
                        },
                        position: None,
                        order: None,
                        initial_posture: None,
                        entry_effects: vec![],
                    },
                    reason: MoveReason::Put,
                }
            }
            ast::CostOperation::Counter(value) => {
                let (action, decision) = super::counters::cost(context, value, path)?;
                parameters.extend(decision);
                action
            }
            ast::CostOperation::Lesson(amount) => {
                let material = ast::Material {
                    n: Some(*amount),
                    any: false,
                    result: None,
                    distinct_by: None,
                    cost_sum_ge: None,
                    sel: ast::PublicQuery {
                        acted: None,
                        not_same_name_as_this: false,
                        traits_any: None,
                        evolved: None,
                        traits_all: Vec::new(),
                        other: false,
                        who: ast::Side::Controller,
                        zone: ast::PublicZone::Ex,
                        kind: None,
                        keyword: None,
                        r#trait: None,
                        name: Some("魔法のアイテム".to_owned()),
                        names: Vec::new(),
                        name_contains: None,
                        cost_eq: None,
                        cost_le: None,
                        cost_ge: None,
                        orig_cost_eq: None,
                        orig_cost_le: None,
                        orig_cost_ge: None,
                        hp_le: None,
                        class: None,
                        not_class: None,
                        token: None,
                        racing: None,
                        r#where: None,
                    },
                };
                let (action, decision) = super::material::lower(
                    context.card_allocator,
                    &mut context.allocator,
                    context.scope,
                    &material,
                    super::material::Operation::Banish,
                    path,
                )?;
                parameters.push(decision);
                action
            }
            ast::CostOperation::ToCemetery(value)
            | ast::CostOperation::ReturnToHand(value)
            | ast::CostOperation::Act(value) => {
                let operation = material_operation(operation, path)?;
                let (action, decision) = super::material::lower(
                    context.card_allocator,
                    &mut context.allocator,
                    context.scope,
                    value,
                    operation,
                    path,
                )?;
                parameters.push(decision);
                action
            }
            ast::CostOperation::ToEx(ast::ExMaterial::Public(value))
            | ast::CostOperation::Banish(ast::BanishMaterial::Public(value)) => {
                let (action, decision) = super::material::lower(
                    context.card_allocator,
                    &mut context.allocator,
                    context.scope,
                    value,
                    material_operation(operation, path)?,
                    path,
                )?;
                parameters.push(decision);
                action
            }
            ast::CostOperation::Banish(ast::BanishMaterial::Grouped(material)) => {
                let (action, decision) = super::material::grouped_banish(
                    context.card_allocator,
                    &mut context.allocator,
                    context.scope,
                    material,
                    path,
                )?;
                parameters.push(decision);
                action
            }
            ast::CostOperation::Banish(ast::BanishMaterial::Hand(material)) => {
                let (action, decision) = super::reveal_cost::banish(context, material, path)?;
                parameters.push(decision);
                action
            }
            ast::CostOperation::Banish(ast::BanishMaterial::Top(material)) => {
                if material.result.is_some()
                    || material.top.n == 0
                    || !matches!(
                        &material.top.who,
                        ast::DeckHolder::Side(ast::LeaderSide::Controller)
                    )
                {
                    return Err(unsupported(path));
                }
                Action::Banish {
                    objects: Selector::Ordered {
                        zone: ZoneRef {
                            player: PlayerRef::Controller {},
                            kind: ZoneKind::Deck,
                        },
                        start: Position::Top {},
                        count: Expr::Literal(super::Nat(material.top.n)),
                        direction: SliceDirection::Forward,
                    },
                }
            }
            ast::CostOperation::ToEx(ast::ExMaterial::Hand(material)) => {
                let (action, decision) =
                    super::reveal_cost::transfer(context, material, true, path)?;
                parameters.push(decision);
                action
            }
            ast::CostOperation::ToDeckBottom(ast::BottomMaterial::Hand(material)) => {
                let (action, decision) =
                    super::reveal_cost::transfer(context, material, false, path)?;
                parameters.push(decision);
                action
            }
            ast::CostOperation::Discard(ast::DiscardCost::Reference { r#ref, .. }) => {
                if r#ref != "this" {
                    return Err(unsupported(path));
                }
                Action::Discard {
                    player: PlayerRef::Controller {},
                    mode: super::super::DiscardMode::All {
                        eligible: super::hand_payment::source(context.card_allocator, path)?,
                    },
                }
            }
            ast::CostOperation::BanishSelf(true) => Action::Banish {
                objects: numeric::holder(),
            },
            ast::CostOperation::Discard(ast::DiscardCost::Variable { n, .. }) => {
                let count = context.pp_amount(&ast::PpAmount::Variable(*n), path)?;
                context.chosen_discard_cost(count, path)?
            }
            ast::CostOperation::Discard(ast::DiscardCost::Material(material)) => {
                super::hand_payment::lower(context.card_allocator, material, path)?
            }
            ast::CostOperation::Discard(ast::DiscardCost::Groups(material)) => {
                super::hand_payment::grouped(context.card_allocator, material, path)?
            }
            ast::CostOperation::Discard(ast::DiscardCost::Random(material)) => {
                context.random_discard_cost(material.n, path)?
            }
            ast::CostOperation::PpMax(amount) if *amount > 0 => Action::Resource {
                player: PlayerRef::Controller {},
                resource: Resource::PpMaximum,
                operation: ResourceOperation::Pay,
                amount: Expr::Literal(Int(
                    i64::try_from(*amount).map_err(|_overflow| unsupported(path))?
                )),
            },
            ast::CostOperation::Pp(amount) => Action::Resource {
                player: PlayerRef::Controller {},
                resource: Resource::PpCurrent,
                operation: ResourceOperation::Pay,
                amount: context.pp_amount(amount, path)?,
            },
            ast::CostOperation::LeaderLife(amount) => Action::Life {
                player: PlayerRef::Controller {},
                change: NumericChange::Add {
                    amount: Expr::Literal(Int(i64::try_from(*amount)
                        .map_err(|_private| unsupported(path))?
                        .checked_neg()
                        .ok_or_else(|| unsupported(path))?)),
                },
            },
            ast::CostOperation::ActSelf(true) => Action::Posture {
                objects: numeric::holder(),
                posture: Posture::Acted,
            },
            ast::CostOperation::SelfToCemetery(true) => Action::Move {
                objects: numeric::holder(),
                movement: MoveSpec {
                    to: MoveDestination::Owners {
                        zone: OwnerZone::Cemetery,
                    },
                    position: None,
                    order: None,
                    initial_posture: None,
                    entry_effects: vec![],
                },
                reason: MoveReason::Put,
            },
            // 「これをデッキの下に置く」 names the source itself, not a revealed binding.
            ast::CostOperation::ToDeckBottom(ast::BottomMaterial::Revealed(material))
                if material.sel.r#in == "this" && material.n == 1 =>
            {
                Action::Move {
                    objects: numeric::holder(),
                    movement: MoveSpec {
                        to: MoveDestination::Owners {
                            zone: OwnerZone::Deck,
                        },
                        position: Some(Position::Bottom {}),
                        order: None,
                        initial_posture: None,
                        entry_effects: vec![],
                    },
                    reason: MoveReason::Put,
                }
            }
            ast::CostOperation::SelfToEx(true)
                if context.activation_zone == Some(ZoneKind::Hand) =>
            {
                Action::Move {
                    objects: super::hand_payment::source(context.card_allocator, path)?,
                    movement: MoveSpec {
                        to: MoveDestination::Owners {
                            zone: OwnerZone::Ex,
                        },
                        position: None,
                        order: None,
                        initial_posture: None,
                        entry_effects: vec![],
                    },
                    reason: MoveReason::Put,
                }
            }
            ast::CostOperation::Reveal(material) => {
                let (action, decision) = super::reveal_cost::field(context, material, path)?;
                parameters.push(decision);
                action
            }
            ast::CostOperation::PpMax(_)
            | ast::CostOperation::ToDeckBottom(ast::BottomMaterial::Revealed(_))
            | ast::CostOperation::BanishSelf(false)
            | ast::CostOperation::ActSelf(false)
            | ast::CostOperation::SelfToCemetery(false)
            | ast::CostOperation::SelfToEx(_) => {
                return Err(unsupported(path));
            }
        };
        let id = context.card_allocator.id(path)?;
        let named = if let ast::CostOperation::Reveal(material) = operation {
            material.result.as_ref()
        } else if let ast::CostOperation::Banish(ast::BanishMaterial::Hand(material)) = operation {
            material.result.as_ref()
        } else if let ast::CostOperation::Banish(ast::BanishMaterial::Public(material)) = operation
        {
            material.result.as_ref()
        } else {
            None
        };
        if let Some(name) = named {
            let receipt = if matches!(action, Action::Reveal { .. }) {
                super::super::ObjectReceipt::Reveal {
                    receipt: super::super::ReceiptReference::new(ReceiptId(id)),
                }
            } else {
                super::super::ObjectReceipt::Movement {
                    receipt: super::super::MovementReceipt::Banish {
                        receipt: super::super::ReceiptReference::new(ReceiptId(id)),
                    },
                }
            };
            context.record_paid_name(name, receipt, path)?;
        }
        if let ast::CostOperation::Discard(ast::DiscardCost::Material(material)) = operation
            && let Some(name) = &material.result
        {
            record_discard(
                context,
                name,
                ReceiptId(id),
                super::hand_payment::cardinality(material, path)?,
                path,
            )?;
        }
        if let ast::CostOperation::Discard(ast::DiscardCost::Reference {
            result: Some(name), ..
        }) = operation
        {
            record_discard(
                context,
                name,
                ReceiptId(id),
                Cardinality {
                    minimum: super::Nat(1),
                    maximum: Some(super::Nat(1)),
                },
                path,
            )?;
        }
        if let ast::CostOperation::ToCemetery(material) = operation {
            context.record_paid_material(material, ReceiptId(id), path)?;
        }
        if let ast::CostOperation::Act(material) = operation {
            context.record_paid_material_acts(material, ReceiptId(id), path)?;
        }
        if let ast::CostOperation::Counter(value) = operation
            && let Some(name) = &value.result
        {
            super::counters::record_result(context, name, ReceiptId(id), path)?;
        }
        steps.push(CostStep {
            keyword,
            materials: None,
            instruction: Box::new(Instruction {
                id: InstructionId(id),
                receipt: ReceiptId(id),
                actor: PlayerRef::Controller {},
                source: source.clone(),
                precondition: None,
                context: InstructionContext::Cost,
                action,
            }),
        });
        if matches!(operation, ast::CostOperation::ToDeck(_)) {
            let shuffle_id = context.card_allocator.id(path)?;
            steps.push(CostStep {
                keyword: None,
                materials: None,
                instruction: Box::new(Instruction {
                    id: InstructionId(shuffle_id),
                    receipt: ReceiptId(shuffle_id),
                    actor: PlayerRef::Controller {},
                    source: source.clone(),
                    precondition: None,
                    context: InstructionContext::Cost,
                    action: Action::Shuffle {
                        deck: PlayerRef::Controller {},
                        scope: super::super::ShuffleScope::FullZone {},
                        randomness: super::super::RandomnessPolicy::FreshRequest,
                    },
                }),
            });
        }
    }
    if !multiple_materials && parameters.len() > 1 {
        return Err(unsupported(path));
    }
    Ok(PlaySpec {
        limit: None,
        captures: vec![],
        parameters,
        costs: CostSpec::Ordered { steps },
    })
}

fn material_operation(
    operation: &ast::CostOperation,
    path: &str,
) -> Result<super::material::Operation, LoweringError> {
    match operation {
        ast::CostOperation::ToCemetery(_) => Ok(super::material::Operation::Put),
        ast::CostOperation::ReturnToHand(_) => Ok(super::material::Operation::Hand),
        ast::CostOperation::Banish(_) => Ok(super::material::Operation::Banish),
        ast::CostOperation::Act(_) => Ok(super::material::Operation::Act),
        ast::CostOperation::ToEx(_) => Ok(super::material::Operation::Ex),
        ast::CostOperation::Counter(_)
        | ast::CostOperation::EarthRite(_)
        | ast::CostOperation::Pp(_)
        | ast::CostOperation::PpMax(_)
        | ast::CostOperation::ToDeck(_)
        | ast::CostOperation::Lesson(_)
        | ast::CostOperation::LeaderLife(_)
        | ast::CostOperation::BanishSelf(_)
        | ast::CostOperation::Discard(_)
        | ast::CostOperation::Reveal(_)
        | ast::CostOperation::ToDeckBottom(_)
        | ast::CostOperation::ActSelf(_)
        | ast::CostOperation::SelfToCemetery(_)
        | ast::CostOperation::SelfToEx(_)
        | ast::CostOperation::FlipUp(_)
        | ast::CostOperation::FlipDown(_)
        | ast::CostOperation::SkipTurn(_) => Err(unsupported(path)),
    }
}

pub(super) fn record_discard(
    context: &mut BodyContext<'_>,
    name: &str,
    receipt: ReceiptId,
    bounds: Cardinality,
    path: &str,
) -> Result<(), LoweringError> {
    if name.is_empty()
        || context.local.observations.contains_key(name)
        || context.local.targets.contains_key(name)
        || context.local.recipient_targets.contains_key(name)
        || context.definitions.contains_key(name)
        || context.local.searches.contains(name)
        || context.local.ex_outputs.contains_key(name)
        || context.receipt_reads.paid_material_acts.contains_key(name)
        || context.receipt_reads.paid_materials.contains_key(name)
        || context.receipt_reads.paid_counters.contains_key(name)
    {
        return Err(unsupported(path));
    }
    context.receipt_reads.discard_bounds.insert(receipt, bounds);
    context.local.observations.insert(
        name.to_owned(),
        super::super::ObjectReceipt::Movement {
            receipt: super::super::MovementReceipt::Discard {
                receipt: super::super::ReceiptReference::new(receipt),
            },
        },
    );
    Ok(())
}
