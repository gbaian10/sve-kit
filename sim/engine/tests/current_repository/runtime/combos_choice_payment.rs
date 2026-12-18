use super::*;
use sve_engine::game::player::{DecisionShape, QuestionShape, SubmissionKind};

fn loaded(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "combos-choice-payment",
    )
    .unwrap()
}

fn position() -> Value {
    let mut initial = draw_position();
    initial["turn"]["elapsed_turns"] = json!({"P1":7_u8,"P2":6_u8});
    initial["players"]["P1"]["zones"]["deck"] = json!([{"id":"drawn","card":"BP01-037"}]);
    initial
}

fn bejeweled_dragon_fanfare(pp: u8, cemetery: Value) -> Game {
    let mut initial = position();
    initial["players"]["P1"]["pp"]["current"] = json!(pp);
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":"BP22-062"}]);
    initial["players"]["P1"]["zones"]["cemetery"] = cemetery;
    let mut game = loaded(&initial);
    game.advance_player_input();
    player_presentation::declare(&mut game, "BP22-062");
    let QuestionShape::Decision(DecisionShape::Pending(pending)) =
        player_presentation::question(&game).shape
    else {
        panic!("Bejeweled Dragon's Fanfare");
    };
    assert_eq!(
        player_presentation::answer(&mut game, Answer::Pending(pending[0].handle)),
        SubmissionKind::Applied,
        "choosing the pending Fanfare starts its mode selection"
    );
    game
}

#[test]
fn bp22_062_finishes_the_second_mode_when_five_pp_cannot_be_paid() {
    let mut game = bejeweled_dragon_fanfare(5, json!([{"id":"ignis","card":"BP22-056"}]));
    assert_eq!(
        player_presentation::answer(&mut game, Answer::Modes(vec![ModeId(2)])),
        SubmissionKind::Applied,
        "the second mode can be declared when its optional fee is declined"
    );
    let QuestionShape::Decision(DecisionShape::Targets(targets)) =
        player_presentation::question(&game).shape
    else {
        panic!("an unaffordable confirmation would let the Fanfare roll back");
    };
    assert_eq!(
        player_presentation::answer(&mut game, Answer::Targets(vec![targets.members[0].handle])),
        SubmissionKind::Applied,
        "choosing Ignis Dragon settles the mode without a payment rollback"
    );
    assert!(
        matches!(
            player_presentation::question(&game).shape,
            QuestionShape::ActionWindow(_)
        ),
        "the Fanfare returns to the main phase after the target answer"
    );
    let view = state(&game);
    assert_eq!(
        view["P1"]["field"],
        json!(["source"]),
        "the unpaid mode adds no follower to the field"
    );
    assert_eq!(
        view["P1"]["cemetery"],
        json!(["ignis"]),
        "the unpaid mode leaves Ignis Dragon in the cemetery"
    );
    assert_eq!(
        view["P1"]["pp"]["current"],
        4_u8,
        "declining the fee preserves the four PP left after entry"
    );
}
