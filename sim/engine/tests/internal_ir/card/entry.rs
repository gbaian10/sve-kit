use super::*;

pub(super) fn own_zone(kind: ZoneKind, scope: u64) -> Selector {
    let mut selector = zone(kind, scope);
    if let Selector::Zone {
        players: selected, ..
    } = &mut selector
    {
        *selected = players(PlayerRelation::SelfPlayer);
    }
    selector
}
pub(super) fn enter(id: u64, objects: Selector) -> Located<Node> {
    instruction(
        id,
        Action::Move {
            objects,
            movement: MoveSpec {
                to: MoveDestination::Shared {
                    zone: ZoneRef {
                        player: PlayerRef::Controller {},
                        kind: ZoneKind::Field,
                    },
                },
                position: None,
                order: None,
                initial_posture: None,
                entry_effects: vec![],
            },
            reason: MoveReason::Put,
        },
    )
}
fn seed() -> Located<Ability> {
    let lowered = lowerer().lower(fanfare::expanded::tree()).unwrap();
    let original = &lowered["BP20-028"].card().abilities[0].node;
    let mut seed = ability(1, original.body.as_ref().unwrap().steps.clone());
    seed.node.kind = AbilityKind::Triggered;
    seed.node.play = None;
    seed.node.trigger.clone_from(&original.trigger);
    seed
}

#[test]
fn trigger_quotas_reject_zero_and_the_activation_consumption_point() {
    for (maximum, consume_at) in [
        (0, ConsumptionPoint::PendingAdmission),
        (2, ConsumptionPoint::PlayCommitted),
    ] {
        let mut trigger = seed();
        trigger.node.trigger.as_mut().unwrap().limit = Some(LimitSpec {
            maximum: Nat(maximum),
            window: LimitWindow::Turn,
            scope: LimitScope::AbilityInstance,
            consume_at,
        });
        WellFormedCardProgram::check(CardProgram {
            abilities: vec![trigger],
            card_play_costs: vec![],
        })
        .unwrap_err();
    }
}
