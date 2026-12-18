
use super::*;

fn trial_game(initial: &Value) -> Game {
    let selected = selection().clone();
    for card in ["CP03-016", "BP01-131", "SD03-005", "BP20-P38"] {
        assert!(
            selected.current.contains_key(card),
            "{card} uses current DSL"
        );
    }
    Game::from_selected_effects(selected, initial, &Value::Null, &Value::Null, "c2-01").unwrap()
}

fn actor(seat: &str) -> PlayerId {
    PlayerId {
        seat: seat_number(seat),
    }
}

fn pending_card(game: &mut Game, card: &str) -> Activation {
    let question = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &question.domain else {
        panic!("pending ability");
    };
    let [option] = options.as_slice() else {
        panic!("one pending ability for this player");
    };
    assert_eq!(
        option.card, card,
        "the expected card owns this pending ability"
    );
    resolved(
        game.answer_internal_card(
            question.actor,
            question.token,
            Answer::Pending(option.handle),
        )
        .unwrap(),
    )
}

#[test]
fn cp03_016_fanfare_draws_once_for_its_controller_and_keeps_the_card_private() {
    for seat in ["P1", "P2"] {
        let opponent = if seat == "P1" { "P2" } else { "P1" };
        let mut initial = draw_position();
        initial["turn"]["active"] = json!(seat);
        initial["players"][seat]["zones"]["hand"] = json!([{"id":"played","card":"CP03-016"}]);
        initial["players"][seat]["zones"]["field"] = json!([{"id":"watcher","card":"CP03-016"}]);
        initial["players"][opponent]["zones"]["field"] = json!([{"id":"enemy","card":"CP03-016"}]);
        initial["players"][seat]["zones"]["deck"] = json!([
            {"id":"private-draw","card":"SD03-005"},
            {"id":"remaining","card":"SD03-005"}
        ]);
        let mut game = trial_game(&initial);
        assert!(matches!(
            game.play_internal_card("played", actor(seat)).unwrap(),
            CardPlay::Entered(_)
        ));
        let before = game.projection(View::Referee).unwrap();
        assert_eq!(before[seat]["hand"], json!([]));
        assert_eq!(before[seat]["pp"]["current"], 8_u64);
        pending_card(&mut game, "CP03-016");
        game.resume_internal_card().unwrap();
        assert!(game.internal_pending_choice().unwrap().is_none());
        let state = game.projection(View::Referee).unwrap();
        assert_eq!(state[seat]["hand"], json!(["private-draw"]));
        assert_eq!(state[seat]["deck"], json!(["remaining"]));
        assert_eq!(state[opponent]["hand"], json!([]));
        let private = game
            .projection(if seat == "P1" { View::P2 } else { View::P1 })
            .unwrap();
        assert!(!private.to_string().contains("private-draw"));
    }
}

#[test]
fn sd03_005_quick_draw_can_play_the_next_quick_in_the_same_end_phase() {
    let mut initial = draw_position();
    initial["players"]["P2"]["pp"] = json!({"current":2_u64,"max":2_u64});
    initial["players"]["P2"]["zones"]["hand"] = json!([{"id":"first","card":"SD03-005"}]);
    initial["players"]["P2"]["zones"]["deck"] = json!([
        {"id":"second","card":"SD03-005"},
        {"id":"private-draw","card":"CP03-016"}
    ]);
    let mut game = trial_game(&initial);
    let before_window = game.projection(View::Referee).unwrap();
    game.play_internal_card("first", actor("P2")).unwrap_err();
    assert_eq!(game.projection(View::Referee).unwrap(), before_window);
    game.internal_rule_action(&json!({"do":"end-phase"}))
        .unwrap();
    for card in ["first", "second"] {
        let question = game.internal_quick_choice().unwrap().unwrap();
        assert_eq!(question.actor, actor("P2"));
        let InputDomain::Quick { options, .. } = &question.domain else {
            panic!("Quick window");
        };
        let [option] = options.as_slice() else {
            panic!("one legal Quick spell")
        };
        assert_eq!(option.card, "SD03-005");
        assert!(game.projection(View::P1).unwrap()["awaiting"]["domain"].is_null());
        let before = game.projection(View::Referee).unwrap();
        game.answer_internal_card(
            actor("P1"),
            question.token,
            Answer::Quick(Some(option.handle)),
        )
        .unwrap_err();
        assert_eq!(game.projection(View::Referee).unwrap(), before);
        resolved(
            game.answer_internal_card(
                question.actor,
                question.token,
                Answer::Quick(Some(option.handle)),
            )
            .unwrap(),
        );
        game.resume_internal_card().unwrap();
        assert!(
            game.projection(View::Referee).unwrap()["P2"]["cemetery"]
                .as_array()
                .unwrap()
                .contains(&json!(card))
        );
    }
    let question = game.internal_quick_choice().unwrap().unwrap();
    assert!(matches!(&question.domain, InputDomain::Quick { options, .. } if options.is_empty()));
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(state["P2"]["pp"]["current"], 0_u64);
    assert_eq!(state["P2"]["hand"], json!(["private-draw"]));
    assert_eq!(state["P2"]["deck"], json!([]));
    assert!(
        !game
            .projection(View::P1)
            .unwrap()
            .to_string()
            .contains("private-draw")
    );
    assert!(matches!(
        game.answer_internal_card(question.actor, question.token, Answer::Quick(None))
            .unwrap(),
        CardPlay::Continued(_)
    ));
}
