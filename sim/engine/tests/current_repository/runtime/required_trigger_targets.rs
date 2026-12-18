use super::event_cemetery::finish_checks;
use super::*;

fn answer_trigger(game: &mut Game, card: &str) -> CardPlay {
    finish_checks(game);
    let question = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &question.domain else {
        panic!("expected the printed ability");
    };
    assert_eq!(options.len(), 1, "one printed occurrence is pending");
    assert_eq!(options[0].card, card, "the selected card triggered");
    game.answer_internal_card(
        question.actor,
        question.token,
        Answer::Pending(options[0].handle),
    )
    .unwrap()
}

fn riko_attacks(initial: &Value) -> (Game, CardPlay) {
    let mut game = game(initial);
    assert_eq!(
        game.internal_rule_action(&json!({"do":"attack","attacker":"source","target":"P2.leader"}))
            .unwrap()
            .outcome,
        "resolved",
        "the attack is declared"
    );
    let play = answer_trigger(&mut game, "CP01-079");
    (game, play)
}

#[test]
fn cp01_079_does_not_declare_an_attack_time_target_with_another_follower() {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["field"] = json!([
        {"id":"source","card":"CP01-079"},{"id":"ally","card":"BP01-037"}
    ]);
    initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"BP01-037"}]);
    let (mut game, play) = riko_attacks(&initial);
    resolved(play);
    finish_checks(&mut game);
    if let Some(question) = game.internal_quick_choice().unwrap() {
        game.answer_internal_card(question.actor, question.token, Answer::Quick(None))
            .unwrap();
        finish_checks(&mut game);
    }
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(state["P2"]["leader"]["life"], 14_u8);
    assert_eq!(state["P2"]["field"], json!(["enemy"]));
}
