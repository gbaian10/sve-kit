use super::*;

pub(super) const fn pp(amount: i64) -> Action {
    Action::Resource {
        player: PlayerRef::Controller {},
        resource: Resource::PpCurrent,
        operation: ResourceOperation::Pay,
        amount: Expr::Literal(Int(amount)),
    }
}

pub(super) fn act() -> Action {
    Action::Posture {
        objects: Selector::Objects {
            objects: vec![ObjectOperand::SourceHolder {}],
        },
        posture: Posture::Acted,
    }
}

pub(super) fn self_to_cemetery() -> Action {
    Action::Move {
        objects: Selector::Objects {
            objects: vec![ObjectOperand::SourceHolder {}],
        },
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
    }
}

pub(super) fn paid_ability(actions: Vec<Action>, body: Vec<Located<Node>>) -> Located<Ability> {
    history_fixture::paid_ability(actions, body).unwrap()
}

#[test]
fn zero_and_exact_pp_payments_keep_receipts_and_share_the_instance() {
    for seat in [1, 2] {
        for amount in [0, 1, 2] {
            let a = paid_ability(vec![pp(amount)], vec![]);
            let mut game = position_with_card(seat, &card(vec![a]));
            let first = activate(&mut game, seat);
            assert_eq!(
                first.progress.receipts[&ReceiptId(100)],
                InstructionOutcome::Payment {
                    characters: vec![],
                    quantity: Quantity {
                        amount: Int(amount),
                        unit: QuantityUnit::Pp
                    },
                    subjects: vec![],
                }
            );
            assert!(matches!(
                first.progress.facts.first(),
                Some(Fact::AbilityPlayed { .. })
            ));
            game.resume_internal_card().unwrap();
            if amount <= 1 {
                let second = activate(&mut game, seat);
                assert_eq!(first.source.instance, second.source.instance);
                assert_ne!(first.execution, second.execution);
                assert_eq!(
                    second.progress.receipts[&ReceiptId(100)],
                    first.progress.receipts[&ReceiptId(100)]
                );
            }
        }
    }
}
