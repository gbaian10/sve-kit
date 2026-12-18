use super::*;

#[test]
fn bp19_019_discount_applies_to_treasure_in_ex_during_its_controllers_turn() {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"barbaros","card":"BP19-019"}]);
    initial["players"]["P1"]["zones"]["ex"] = json!([{"id":"flag","card":"BP19-P33"}]);
    let mut board = game(&initial);
    let CardPlay::Awaiting(question) = board
        .play_internal_card("flag", PlayerId { seat: 1 })
        .unwrap()
    else {
        panic!("flag target");
    };
    let InputDomain::Targets(domain) = &question.domain else {
        panic!("target");
    };
    assert_eq!(domain.members.len(), 1);
    resolved(
        board
            .answer_internal_card(
                question.actor,
                question.token,
                Answer::Targets(vec![domain.members[0].handle]),
            )
            .unwrap(),
    );
    let state = board.projection(View::Referee).unwrap();
    assert_eq!(state["P1"]["pp"]["current"], 10_u8);
    assert_eq!(state["objects"]["barbaros"]["power"], 4_u8);
    assert_eq!(state["P2"]["leader"]["life"], 19_u8);
}
