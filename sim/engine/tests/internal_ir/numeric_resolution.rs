//! Synthetic resolution expiry, damage preservation and caller check timing.

use super::*;

fn transient(id: u64, patch: CharacteristicPatch) -> Located<Node> {
    modify(
        id,
        zone(ZoneKind::Field, 400_u64.saturating_add(id)),
        patch,
        DurationEnd::EndResolution {},
    )
}

fn stats(board: &Game, attack: i64, hp: i64, maximum: i64, damage: i64) {
    let before = exact_authority(board);
    for view in [View::P1, View::P2, View::Referee] {
        let projection = board.projection(view).unwrap();
        let object = &projection["objects"]["f"];
        assert_eq!(
            object["power"], attack,
            "effective attack after expiry processing"
        );
        assert_eq!(
            object["hp"], hp,
            "effective current life after expiry processing"
        );
        assert_eq!(
            object["max_hp"], maximum,
            "undamaged life after expiry processing"
        );
        assert_eq!(object["damage"], damage, "expiry preserves current damage");
        assert_eq!(
            object["generation"], 0,
            "the follower must remain in its original field generation"
        );
    }
    assert_eq!(
        exact_authority(board),
        before,
        "projecting effective stats must be read-only"
    );
}

#[test]
fn overflow_revealed_by_expiry_rolls_back_the_entire_closed_execution() {
    for seat in [1, 2] {
        let mut board = game(seat, 1);
        run(
            &mut board,
            vec![modify(
                1,
                zone(ZoneKind::Field, 440),
                set::set_patch(Stat::Attack, i64::MAX),
                DurationEnd::NoTemporalExpiry {},
            )],
            seat,
        );
        let steps = vec![transient(1, pair(-1, 0)), buff(2, 1, 0), draw(3, 1)];
        unchanged(&mut board, &checked(steps.clone()), seat);
        let mut pending = steps;
        pending.push(integer_choice(4, 1));
        let origin = board.clone();
        run(&mut board, pending, seat);
        stats(&board, i64::MAX, 3, 3, 0);
        let question = board.internal_decision(View::Referee).unwrap();
        let published = board.clone();
        board
            .answer_internal(PlayerId { seat }, question.token, Answer::Integer(Nat(0)))
            .unwrap_err();
        transactions::assert_reverted_from(&board, &origin, &published);
    }
}
