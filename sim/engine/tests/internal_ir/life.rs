use super::*;

fn life(id: u64, change: NumericChange) -> Located<Node> {
    instruction(
        id,
        Action::Life {
            player: PlayerRef::Controller {},
            change,
        },
    )
}

fn add(id: u64, amount: i64) -> Located<Node> {
    life(
        id,
        NumericChange::Add {
            amount: Expr::Literal(Int(amount)),
        },
    )
}

fn set(id: u64, amount: i64) -> Located<Node> {
    life(
        id,
        NumericChange::Set {
            amount: Expr::Literal(Int(amount)),
        },
    )
}

#[test]
fn synthetic_zero_and_unchanged_set_keep_receipts_but_emit_no_life_fact() {
    let mut game = game(1, 0);
    let result = game
        .execute_internal(
            &checked(vec![add(1, 0), set(2, 20)]),
            &source("synthetic"),
            context(1),
        )
        .unwrap();
    assert_eq!(result.facts, vec![]);
    for id in [1, 2] {
        assert!(
            matches!(result.receipts[&ReceiptId(id)], InstructionOutcome::Life(event)
            if event.before == Int(20) && event.after == Int(20) && event.delta == Int(0))
        );
    }
    let result = game
        .execute_internal(&checked(vec![set(1, 25)]), &source("synthetic"), context(1))
        .unwrap();
    assert!(matches!(result.facts.as_slice(), [Fact::LifeChange(event)] if event.delta == Int(5)));
}

#[test]
fn synthetic_life_overflow_restores_an_earlier_draw_and_life_change() {
    for change in [add(3, i64::MAX), set(3, i64::MIN)] {
        let mut game = game(1, 2);
        let before = exact_authority(&game);
        game.execute_internal(
            &checked(vec![draw(1, 1), add(2, 3), change]),
            &source("synthetic"),
            context(1),
        )
        .unwrap_err();
        assert_eq!(exact_authority(&game), before);
    }
}
