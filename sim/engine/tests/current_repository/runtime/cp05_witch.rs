
use super::*;

const PLAYER: PlayerId = PlayerId { seat: 1 };

fn answer(game: &mut Game, question: &DecisionView, answer: Answer) -> CardPlay {
    game.answer_internal_card(question.actor, question.token, answer)
        .unwrap()
}

fn answer_single_target(game: &mut Game, play: CardPlay) -> CardPlay {
    let question = awaiting(play);
    let InputDomain::Targets(domain) = &question.domain else {
        panic!("expected one target");
    };
    assert_eq!(
        domain.members.len(),
        1,
        "the test position has one eligible card"
    );
    answer(
        game,
        &question,
        Answer::Targets(vec![domain.members[0].handle]),
    )
}

#[test]
fn ars_gloria_picks_a_matching_card_and_orders_the_other_three() {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":"CP05-053"}]);
    initial["players"]["P1"]["zones"]["deck"] = json!([
        {"id":"first","card":"CP05-052"},{"id":"chosen","card":"CP05-041"},
        {"id":"second","card":"CP05-038"},{"id":"third","card":"BP01-037"}
    ]);
    let mut game = game(&initial);
    let play = game.play_internal_card("source", PLAYER).unwrap();
    let order = awaiting(answer_single_target(&mut game, play));
    let InputDomain::Order(cards) = &order.domain else {
        panic!("expected bottom ordering");
    };
    assert_eq!(cards.len(), 3);
    resolved(answer(
        &mut game,
        &order,
        Answer::Order(cards.iter().rev().map(|card| card.handle).collect()),
    ));
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(state["P1"]["hand"], json!(["chosen"]));
    assert_eq!(state["P1"]["deck"], json!(["third", "second", "first"]));
}
