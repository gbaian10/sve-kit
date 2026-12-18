use super::*;
use sve_engine::game::internal::SearchAnswer;

fn in_hand(card: &str, library: &[(&str, &str)]) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":card}]);
    initial["players"]["P1"]["zones"]["deck"] = Value::Array(
        library
            .iter()
            .map(|(id, number)| json!({"id":id,"card":number}))
            .collect(),
    );
    initial
}

// Collaboration cards need the registered title rules.
fn game(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "result-card-condition",
    )
    .unwrap()
}

fn finish(game: &mut Game, mut play: CardPlay) {
    while let CardPlay::Awaiting(question) = play {
        let answer = match &question.domain {
            InputDomain::WardEntry { .. } => Answer::WardEntry(false),
            InputDomain::Targets(domain) => {
                Answer::Targets(domain.members.iter().take(1).map(|m| m.handle).collect())
            }
            InputDomain::Search(domain) => Answer::Search(SearchAnswer::Ungrouped(
                domain.cards.iter().take(1).map(|card| card.handle).collect(),
            )),
            other => panic!("unexpected decision: {other:?}"),
        };
        play = game
            .answer_internal_card(question.actor, question.token, answer)
            .unwrap();
    }
}

fn play(card: &str, library: &[(&str, &str)]) -> Game {
    let mut game = game(&in_hand(card, library));
    let step = game.play_internal_card("source", actor()).unwrap();
    finish(&mut game, step);
    triggers(&mut game);
    game
}

fn triggers(game: &mut Game) {
    loop {
        if game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
            game.resume_internal_card().unwrap();
        }
        let Some(question) = game.internal_pending_choice().unwrap() else {
            break;
        };
        let InputDomain::Pending(options) = &question.domain else {
            panic!("pending ability expected")
        };
        let step = game
            .answer_internal_card(question.actor, question.token, Answer::Pending(options[0].handle))
            .unwrap();
        finish(game, step);
    }
}

fn hand(game: &Game) -> Value {
    game.projection(View::Referee).unwrap()["P1"]["hand"].clone()
}

#[test]
fn bp17_045_draws_only_when_a_milled_card_is_not_witch() {
    let witch_only = play(
        "BP17-045",
        &[("w1", "CSD02a-004"), ("w2", "BP17-045"), ("rest", "BP01-171")],
    );
    let state = witch_only.projection(View::Referee).unwrap();
    assert_eq!(state["P1"]["cemetery"], json!(["w1", "w2"]));
    assert_eq!(hand(&witch_only), json!([]), "two Witch cards draw nothing");

    let mixed = play(
        "BP17-045",
        &[("w1", "CSD02a-004"), ("neutral", "BP01-171"), ("rest", "BP03-066")],
    );
    assert_eq!(hand(&mixed), json!(["rest"]), "a neutral card draws one");
}
