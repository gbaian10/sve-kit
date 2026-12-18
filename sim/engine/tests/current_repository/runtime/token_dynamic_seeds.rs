use super::*;

fn finish(game: &mut Game, mut play: CardPlay, mode: usize, expect_targets: bool) -> CardPlay {
    while let CardPlay::Awaiting(question) = play {
        let answer = if let InputDomain::Modes { modes, .. } = &question.domain {
            Answer::Modes(vec![modes[mode]])
        } else if let InputDomain::Targets(targets) = &question.domain {
            assert!(expect_targets, "this play should reach target selection");
            Answer::Targets(
                targets
                    .members
                    .iter()
                    .take(1)
                    .map(|member| member.handle)
                    .collect(),
            )
        } else if matches!(question.domain, InputDomain::WardEntry { .. }) {
            Answer::WardEntry(false)
        } else {
            panic!("unexpected printed question");
        };
        play = game
            .answer_internal_card(question.actor, question.token, answer)
            .unwrap();
    }
    play
}

fn trigger(game: &mut Game, expect_targets: bool) -> CardPlay {
    let question = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &question.domain else {
        panic!("fanfare trigger");
    };
    let play = game
        .answer_internal_card(
            question.actor,
            question.token,
            Answer::Pending(options.first().unwrap().handle),
        )
        .unwrap();
    finish(game, play, 0, expect_targets)
}

#[test]
fn noble_fairy_destroys_then_creates_for_opponent_only_with_combo_three() {
    for (prior, has_target) in [(1_usize, true), (2, true), (2, false)] {
        let mut initial = draw_position();
        initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":"BP01-014"}]);
        initial["players"]["P1"]["zones"]["ex"] = json!([
            {"id":"first","card":"BP07-T02"},{"id":"second","card":"BP07-T02"}]);
        if has_target {
            initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"BP01-037"}]);
        }
        let mut game = game(&initial);
        for repair in ["first", "second"].iter().take(prior) {
            resolved(game.play_internal_card(repair, actor()).unwrap());
            game.resume_internal_card().unwrap();
        }
        let play = game.play_internal_card("source", actor()).unwrap();
        assert!(matches!(
            finish(&mut game, play, 0, false),
            CardPlay::Entered(_)
        ));
        let fanfare = trigger(&mut game, prior == 2 && has_target);
        let state = game.projection(View::Referee).unwrap();
        assert_eq!(state["P1"]["field"], json!(["source"]));
        let enemies = state["P2"]["field"].as_array().unwrap();
        if !has_target {
            assert_eq!(
                fanfare,
                CardPlay::Cancelled,
                "active Combo requires a follower target"
            );
            assert_eq!(enemies, &Vec::<Value>::new(), "no Fairy is created");
            continue;
        }
        resolved(fanfare);
        assert_eq!(enemies.len(), 1);
        if prior == 2 {
            assert_eq!(state["P2"]["cemetery"], json!(["enemy"]));
            let fairy = enemies.first().unwrap().as_str().unwrap();
            assert_ne!(fairy, "enemy");
            assert_eq!(state["objects"][fairy]["card"], "BP01-T03");
            assert_eq!(state["objects"][fairy]["power"], 1_u8);
        } else {
            assert_eq!(enemies.as_slice(), &[json!("enemy")]);
            assert_eq!(state["P2"]["cemetery"], json!([]));
        }
    }
}

#[test]
fn dynamic_creation_fills_only_available_field_slots_even_against_a_full_opponent_field() {
    for number in ["BP02-081", "BP02-082"] {
        for own_count in [4_usize, 5] {
            let mut initial = draw_position();
            initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":number}]);
            initial["players"]["P1"]["zones"]["field"] = Value::Array(
                (0..own_count)
                    .map(|index| json!({"id":format!("own{index}"),"card":"BP01-037"}))
                    .collect(),
            );
            initial["players"]["P2"]["zones"]["field"] = Value::Array(
                (0..5_usize)
                    .map(|index| json!({"id":format!("enemy{index}"),"card":"BP01-037"}))
                    .collect(),
            );
            let mut game = game(&initial);
            let play = game.play_internal_card("source", actor()).unwrap();
            resolved(finish(&mut game, play, 0, false));
            let state = game.projection(View::Referee).unwrap();
            let field = state["P1"]["field"].as_array().unwrap();
            assert_eq!(field.len(), 5);
            assert_eq!(
                field
                    .iter()
                    .filter(|id| state["objects"][id.as_str().unwrap()]["card"] == "BP01-T15")
                    .count(),
                5_usize - own_count
            );
            assert_eq!(state["P2"]["field"].as_array().unwrap().len(), 5);
            assert_eq!(state["P1"]["cemetery"], json!(["source"]));
        }
    }
}
