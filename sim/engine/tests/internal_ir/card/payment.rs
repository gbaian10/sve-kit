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

#[test]
fn failed_interactive_execution_preserves_preexisting_paid_ability_authority() {
    for seat in [1, 2] {
        let a = paid_ability(vec![pp(1), act()], vec![draw(1, 1)]);
        let mut game = position_with_card(seat, &card(vec![a]));
        let paid = activate(&mut game, seat);
        assert!(paid.progress.complete);
        game.resume_internal_card().unwrap();
        let origin = game.clone();
        let program = checked(vec![up_to(70, 1), draw(71, 10_001)]);
        game.execute_internal(&program, &source("synthetic"), context(seat))
            .unwrap();
        let question = game.internal_decision(View::Referee).unwrap();
        game.answer_internal(
            question.actor,
            question.token,
            Answer::Stepwise(StepwiseAnswer::Continue),
        )
        .unwrap_err();
        transactions::assert_restored(&game, &origin);
        let actor = if seat == 1 { "P1" } else { "P2" };
        assert_eq!(
            game.projection(View::Referee).unwrap()[actor]["pp"]["current"],
            1
        );
        assert_eq!(
            game.projection(View::Referee).unwrap()["objects"]["s"]["acted"],
            true
        );
    }
}

#[test]
fn life_cost_insufficiency_rolls_back_prior_payments_and_exact_life_can_reach_zero() {
    for seat in [1, 2] {
        let actor = if seat == 1 { "P1" } else { "P2" };
        for amount in [20_i64, 21] {
            let life = Action::Life {
                player: PlayerRef::Controller {},
                change: NumericChange::Add {
                    amount: Expr::Literal(Int(-amount)),
                },
            };
            let a = paid_ability(vec![pp(1), life], vec![draw(1, 0)]);
            let mut game = position_with_card(seat, &card(vec![a]));
            if amount == 21 {
                let before = exact_authority(&game);
                game.activate_internal_card("s", AbilityId(1), PlayerId { seat })
                    .unwrap_err();
                assert_eq!(exact_authority(&game), before);
            } else {
                let result = activate(&mut game, seat);
                assert!(
                    matches!(result.progress.facts.first(), Some(Fact::LifeChange(event)) if event.after == Int(0))
                );
                let state = game.projection(View::Referee).unwrap();
                assert_eq!(state[actor]["leader"]["life"], 0);
                assert_ne!(state["game"]["ended"], true);
                game.resume_internal_card().unwrap();
                assert_eq!(
                    game.projection(View::Referee).unwrap()["game"]["ended"],
                    true
                );
            }
        }
    }
}
