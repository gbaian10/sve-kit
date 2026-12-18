use super::*;
use sve_engine::game::player::{
    Command, Input, MainActionAnswer, MainIntentKind, QuestionShape, SubmissionKind, Viewer,
};

fn position() -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["leader"]["life"] = json!(10_u8);
    initial["players"]["P1"]["zones"]["deck"] = json!([
        {"id":"top","card":"BP01-037"},{"id":"next","card":"BP01-037"}
    ]);
    initial
}

#[test]
fn shining_gold_coin_can_be_played_as_a_zero_pp_spell_without_activating_it() {
    let mut initial = position();
    initial["players"]["P1"]["pp"]["current"] = json!(0_u8);
    initial["players"]["P1"]["zones"]["ex"] = json!([{"id":"coin","card":"BP14-T02"}]);
    let mut board = game(&initial);
    board.advance_player_input();
    let Input::Question(question) = board.input(Viewer::P1) else {
        panic!("main phase question");
    };
    let QuestionShape::ActionWindow(actions) = question.shape else {
        panic!("main action window");
    };
    let play = actions
        .intents
        .into_iter()
        .find(|intent| matches!(&intent.kind, MainIntentKind::Play { card } if card.properties.card == "BP14-T02"))
        .expect("a single coin can be played at zero PP");
    assert_eq!(
        board.submit_player(
            Viewer::P1,
            Command::MainAction { token: question.token, intent: play.id, answer: MainActionAnswer::None }
        ).kind,
        SubmissionKind::Applied
    );
    let state = board.projection(View::Referee).unwrap();
    assert_eq!(state["P1"]["pp"]["current"], 0_u8);
    assert_eq!(state["P1"]["ex"], json!([]));
    assert_eq!(state["P1"]["cemetery"], json!([]));
    assert!(state["objects"].get("coin").is_none());
    assert_eq!(state["P1"]["leader"]["life"], 10_u8);
    assert_eq!(state["P1"]["hand"], json!([]));
    assert_eq!(state["P1"]["deck"], json!(["top", "next"]));
}

#[test]
fn shining_gold_coin_banishes_itself_and_two_other_own_coins_before_healing_and_drawing() {
    let mut initial = position();
    initial["players"]["P1"]["zones"]["ex"] = json!([
        {"id":"source","card":"BP14-T02"},{"id":"a","card":"BP14-T02"},
        {"id":"b","card":"BP14-T02"},{"id":"unrelated","card":"BP01-037"}
    ]);
    initial["players"]["P2"]["zones"]["ex"] = json!([{"id":"foreign","card":"BP14-T02"}]);
    let mut board = game(&initial);
    let CardPlay::Awaiting(question) = board
        .activate_internal_card("source", AbilityId(1), actor())
        .unwrap()
    else {
        panic!("materials");
    };
    let InputDomain::CostMaterials(domain) = &question.domain else {
        panic!("materials");
    };
    assert_eq!(domain.members.len(), 2);
    assert_eq!(domain.cardinality.minimum, Nat(2));
    let before = board.projection(View::Referee).unwrap();
    assert_eq!(before["P1"]["pp"]["current"], 10_u8);
    assert_eq!(before["P1"]["ex"].as_array().unwrap().len(), 4);
    resolved(
        board
            .answer_internal_card(
                actor(),
                question.token,
                Answer::CostMaterials(domain.members.iter().map(|m| m.handle).collect()),
            )
            .unwrap(),
    );
    let state = board.projection(View::Referee).unwrap();
    assert_eq!(state["P1"]["pp"]["current"], 9_u8);
    assert_eq!(state["P1"]["leader"]["life"], 11_u8);
    assert_eq!(state["P1"]["hand"], json!(["top"]));
    assert_eq!(state["P1"]["ex"], json!(["unrelated"]));
    assert_eq!(state["P2"]["ex"], json!(["foreign"]));
}
