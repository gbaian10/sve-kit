use super::*;

fn rules_game(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "same-name-cost",
    )
    .unwrap()
}

fn main_phase(field: Value) -> Game {
    let mut initial = draw_position();
    initial["turn"]["active"] = json!("P2");
    initial["players"]["P1"]["zones"]["field"] = field;
    initial["players"]["P1"]["zones"]["deck"] = json!([
        {"id":"draw","card":"BP01-037"},
        {"id":"draw_b","card":"BP01-037"}
    ]);
    initial["players"]["P2"]["zones"]["deck"] = json!([{"id":"enemy_draw","card":"BP01-037"}]);
    let mut game = rules_game(&initial);
    assert_eq!(
        game.internal_rule_action(&json!({"do":"end-phase"}))
            .unwrap()
            .outcome,
        "resolved",
        "the opponent turn ends"
    );
    loop {
        while game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
            game.resume_internal_card().unwrap();
        }
        // The main-phase trigger waits for its controller before anyone may Quick.
        if game.internal_pending_choice().unwrap().is_some() {
            break;
        }
        let Some(quick) = game.internal_quick_choice().unwrap() else {
            break;
        };
        game.answer_internal_card(quick.actor, quick.token, Answer::Quick(None))
            .unwrap();
    }
    game
}

fn resolve_pending(game: &mut Game) {
    while let Some(pending) = game.internal_pending_choice().unwrap() {
        let InputDomain::Pending(options) = &pending.domain else {
            panic!("expected the main-phase trigger");
        };
        resolved(
            game.answer_internal_card(
                pending.actor,
                pending.token,
                Answer::Pending(options[0].handle),
            )
            .unwrap(),
        );
        while game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
            game.resume_internal_card().unwrap();
        }
    }
}

#[test]
fn cp01_076_returns_itself_unless_a_differently_named_mejiro_follower_stays() {
    for (printing, twin) in [
        ("CP01-076", "CP01-P58"),
        ("CP01-P58", "CSD01-028"),
        ("CSD01-028", "CP01-076"),
    ] {
        let mut alone =
            main_phase(json!([{"id":"source","card":printing},{"id":"twin","card":twin}]));
        resolve_pending(&mut alone);
        let state = alone.projection(View::Referee).unwrap();
        assert!(
            state["P1"]["hand"].as_array().unwrap().contains(&json!("source")),
            "a same-named Mejiro Ardan does not keep {printing} on the field"
        );
        let mut kept = main_phase(json!([
            {"id":"source","card":printing},
            {"id":"mejiro","card":"CP01-072"}
        ]));
        resolve_pending(&mut kept);
        let kept_state = kept.projection(View::Referee).unwrap();
        assert!(
            kept_state["P1"]["field"].as_array().unwrap().contains(&json!("source")),
            "another Mejiro follower keeps {printing} on the field"
        );
    }
}
