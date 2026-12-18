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
