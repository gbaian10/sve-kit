//! Successful movement projections and independent observed-deck remainder fragments.

use super::ordering::{look, looked, order};
use super::*;
use sve_engine::game::internal::InputDomain;

const fn view(seat: u32) -> View {
    if seat == 1 { View::P1 } else { View::P2 }
}
const fn seat_name(seat: u32) -> &'static str {
    if seat == 1 { "P1" } else { "P2" }
}
const fn moved(id: u64) -> MovementReceipt {
    MovementReceipt::Move {
        receipt: ReceiptReference::new(ReceiptId(id)),
    }
}
const fn before(receipt: MovementReceipt) -> Selector {
    Selector::ReceiptMembers {
        receipt: ObjectReceipt::Movement { receipt },
        projection: MemberProjection::Before,
    }
}
const fn after(receipt: MovementReceipt) -> Selector {
    Selector::MoveAfter {
        receipt,
        permission: FollowPermission::SameEffectExplicitReference {},
    }
}
fn count(objects: Selector) -> Expr<Int> {
    Expr::Compute(Box::new(IntOperation::FromNat {
        value: Expr::Compute(Box::new(NatOperation::Count { objects })),
    }))
}
pub(super) fn put_ex(id: u64, objects: Selector) -> Located<Node> {
    instruction(
        id,
        Action::Move {
            objects,
            movement: MoveSpec {
                to: MoveDestination::Shared {
                    zone: ZoneRef {
                        player: PlayerRef::Controller {},
                        kind: ZoneKind::Ex,
                    },
                },
                initial_posture: None,
                entry_effects: vec![],
                position: None,
                order: None,
            },
            reason: MoveReason::Put,
        },
    )
}
fn position(seat: u32, full: bool) -> Value {
    let mut position = setup(
        seat,
        json!([
            {"id":"d0","card":"unit-follower"}, {"id":"d1","card":"unit-follower"},
            {"id":"d2","card":"unit-follower"}, {"id":"d3","card":"unit-spell"}
        ]),
    );
    position["players"][seat_name(seat)]["zones"]["ex"] = if full {
        json!([
            {"id":"e0","card":"unit-follower"}, {"id":"e1","card":"unit-follower"},
            {"id":"e2","card":"unit-follower"}, {"id":"e3","card":"unit-follower"},
            {"id":"e4","card":"unit-follower"}
        ])
    } else {
        json!([])
    };
    position
}
fn make_game(seat: u32, full: bool) -> Game {
    Game::new(
        catalog(),
        &position(seat, full),
        &Value::Null,
        &Value::Null,
        "successful-projection",
    )
    .unwrap()
}
fn execute(game: &mut Game, seat: u32, steps: Vec<Located<Node>>) -> Progress {
    game.execute_internal(&checked(steps), &source("synthetic"), context(seat))
        .unwrap()
}
#[expect(
    clippy::panic,
    reason = "The instruction must produce its typed card outcome."
)]
fn drawn(progress: &Progress, id: u64) -> u64 {
    let Some(InstructionOutcome::Cards(outcome)) = progress.receipts.get(&ReceiptId(id)) else {
        panic!("draw receipt");
    };
    outcome.actual.0
}

#[test]
fn successful_after_is_usable_but_reordering_revokes_old_look_authority() {
    for seat in [1, 2] {
        let mut game = make_game(seat, false);
        let result = execute(
            &mut game,
            seat,
            vec![
                look(1, 1),
                put_ex(2, looked(1)),
                movement::put(3, after(moved(2)), OwnerZone::Cemetery),
                draw_value(4, count(before(moved(3)))),
            ],
        );
        assert_eq!(drawn(&result, 4), 1);
        assert_eq!(
            game.projection(View::Referee).unwrap()[seat_name(seat)]["cemetery"],
            json!(["d0"])
        );

        let mut revoked = make_game(seat, false);
        let origin = revoked.clone();
        execute(
            &mut revoked,
            seat,
            vec![
                look(1, 1),
                order(2, looked(1), Position::Bottom {}),
                put_ex(3, looked(1)),
            ],
        );
        let question = revoked.internal_decision(view(seat)).unwrap();
        let published = revoked.clone();
        revoked
            .answer_internal(PlayerId { seat }, question.token, Answer::Order(vec![0]))
            .unwrap_err();
        transactions::assert_reverted_from(&revoked, &origin, &published);
        assert!(revoked.internal_decision(view(seat)).is_none());
    }
}

#[test]
fn observed_move_allocates_remaining_ex_capacity_without_public_deck_coordinates() {
    for seat in [1, 2] {
        let mut initial = position(seat, true);
        initial["players"][seat_name(seat)]["zones"]["ex"]
            .as_array_mut()
            .unwrap()
            .pop();
        let mut game = Game::new(
            catalog(),
            &initial,
            &Value::Null,
            &Value::Null,
            "observed-capacity",
        )
        .unwrap();
        let progress = execute(&mut game, seat, vec![look(1, 2), put_ex(2, looked(1))]);
        assert!(
            !progress.complete,
            "allocation suspends before any physical arrival"
        );
        let question = game.internal_decision(view(seat)).unwrap();
        let InputDomain::SearchPartition(domain) = &question.domain else {
            panic!("observed capacity allocation")
        };
        assert_eq!(
            domain.cardinality,
            Cardinality {
                minimum: Nat(1),
                maximum: Some(Nat(1))
            }
        );
        assert!(
            domain.cards.iter().all(|card| card.object.is_none()),
            "private deck coordinates stay authority-only"
        );
        let saved = exact_authority(&game);
        for handles in [vec![], vec![0, 0], vec![0, 1], vec![99]] {
            game.answer_internal(
                question.actor,
                question.token,
                Answer::SearchPartition(handles),
            )
            .unwrap_err();
            assert_eq!(
                exact_authority(&game),
                saved,
                "invalid allocations leave observations and moves untouched"
            );
        }
        let result = game
            .answer_internal(
                question.actor,
                question.token,
                Answer::SearchPartition(vec![domain.cards[1].handle]),
            )
            .unwrap();
        assert!(
            result.complete,
            "one allocation completes the observed movement"
        );
        let Some(InstructionOutcome::Move(outcome)) = result.receipts.get(&ReceiptId(2)) else {
            panic!("move receipt")
        };
        assert_eq!(
            outcome.moved.len(),
            2,
            "both attempted original members remain in the receipt"
        );
        assert_eq!(
            outcome
                .moved
                .iter()
                .filter(|item| item.after.is_some())
                .count(),
            1
        );
    }
}
