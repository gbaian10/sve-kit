use super::*;

fn position(card: &str, zone: &str, construction: &str, title: &str) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["construction"] = json!(construction);
    initial["players"]["P1"]["title_code"] = json!(title);
    initial["players"]["P1"]["leader"]["life"] = json!(10_u8);
    initial["players"]["P1"]["zones"][zone] = json!([{"id":"source","card":card}]);
    initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"BP01-037"}]);
    initial
}

fn from_position(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "ub",
    )
    .unwrap()
}

fn trigger(game: &mut Game, card: &str) -> CardPlay {
    let question = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &question.domain else {
        panic!("pending")
    };
    let option = options.iter().find(|option| option.card == card).unwrap();
    game.answer_internal_card(
        question.actor,
        question.token,
        Answer::Pending(option.handle),
    )
    .unwrap()
}

fn qualified(activation: &Activation) {
    assert_eq!(
        activation
            .progress
            .facts
            .iter()
            .filter(|fact| matches!(
                fact,
                Fact::AbilityPlayed {
                    qualification: AbilityQualification::UnionBurst,
                    ..
                }
            ))
            .count(),
        1,
        "one proper UB play regardless of body facts"
    );
}

#[test]
fn suzume_printings_heal_only_in_the_bound_title_construction() {
    for card in ["CP04-105", "CP04-P81"] {
        for (construction, title, enabled) in [
            ("title", "princess_connect_re_dive", true),
            ("class", "princess_connect_re_dive", false),
            ("crossover", "princess_connect_re_dive", false),
            ("title", "umamusume_pretty_derby", false),
        ] {
            let initial = position(card, "hand", construction, title);
            let mut game = from_position(&initial);
            assert!(matches!(
                game.play_internal_card("source", PlayerId { seat: 1 })
                    .unwrap(),
                CardPlay::Entered(_)
            ));
            if enabled {
                qualified(&resolved(trigger(&mut game, card)));
            } else {
                while game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
                    game.resume_internal_card().unwrap();
                }
                assert!(game.internal_pending_choice().unwrap().is_none());
            }
            assert_eq!(
                game.projection(View::Referee).unwrap()["P1"]["leader"]["life"],
                if enabled { 12_u8 } else { 10_u8 }
            );
        }
    }
}
