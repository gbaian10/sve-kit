use super::*;

#[test]
fn bp05_078_keeps_the_printed_provider_when_granting_inside_a_choice() {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"spell","card":"BP05-078"}]);
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"ally","card":"BP01-037"}]);
    let mut game = game(&initial);
    let life = game.projection(View::Referee).unwrap()["P1"]["leader"]["life"].clone();
    let CardPlay::Awaiting(modes) = game
        .play_internal_card("spell", PlayerId { seat: 1 })
        .unwrap()
    else {
        panic!("modes");
    };
    let CardPlay::Awaiting(targets) = game
        .answer_internal_card(modes.actor, modes.token, Answer::Modes(vec![ModeId(1)]))
        .unwrap()
    else {
        panic!("target");
    };
    resolved(
        game.answer_internal_card(targets.actor, targets.token, Answer::Targets(vec![0]))
            .unwrap(),
    );
    let view = game.projection(View::Referee).unwrap();
    assert_eq!(view["objects"]["ally"]["keywords"], json!(["突進"]));
    assert_eq!(
        view["P1"]["leader"]["life"].as_i64().unwrap(),
        life.as_i64().unwrap() - 1
    );
}
