use super::*;

#[test]
fn dragoweapon_selects_before_paying_and_adds_health_and_armament() {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["field"] = json!([
        {"id":"weapon","card":"BP02-T07"},
        {"id":"dragon","card":"BP01-092"}
    ]);
    let mut board = game(&initial);
    let before = board.projection(View::Referee).unwrap()["objects"]["dragon"]["hp"]
        .as_i64()
        .unwrap();
    let CardPlay::Awaiting(question) = board
        .activate_internal_card("weapon", AbilityId(1), actor())
        .unwrap()
    else {
        panic!("target");
    };
    assert!(matches!(question.domain, InputDomain::Targets(_)));
    assert_eq!(
        board.projection(View::Referee).unwrap()["P1"]["field"],
        json!(["weapon", "dragon"])
    );
    resolved(
        board
            .answer_internal_card(actor(), question.token, Answer::Targets(vec![0]))
            .unwrap(),
    );
    let state = board.projection(View::Referee).unwrap();
    assert_eq!(state["objects"]["dragon"]["hp"], before + 1);
    assert!(
        state["objects"]["dragon"]["traits"]
            .as_array()
            .unwrap()
            .contains(&json!("武装"))
    );
    assert!(
        !state["P1"]["field"]
            .as_array()
            .unwrap()
            .contains(&json!("weapon"))
    );
}
