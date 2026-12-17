use super::*;

fn lowered(activate: Value) -> WellFormedCardProgram {
    let mut tree = fanfare::expanded::tree().clone();
    let mut seed = tree["cards"]["BP01-041"].clone();
    seed["abilities"][0]["activate"] = activate;
    tree["cards"] = json!({"unit-follower":seed});
    lowerer().lower(&tree).unwrap()["unit-follower"].clone()
}

fn ex_follower(program: &WellFormedCardProgram) -> Game {
    let mut initial = setup(1, json!([]));
    initial["players"]["P1"]["zones"]["field"] = json!([]);
    initial["players"]["P1"]["zones"]["hand"] = json!([]);
    initial["players"]["P1"]["zones"]["ex"] = json!([{"id":"s","card":"unit-follower"}]);
    let mut board = Game::new(
        catalog(),
        &initial,
        &Value::Null,
        &Value::Null,
        "ex-follower",
    )
    .unwrap();
    board.load_internal_card("unit-follower", program).unwrap();
    board
        .load_internal_card("unit-spell", &card(vec![]))
        .unwrap();
    board
}

#[test]
fn acting_itself_still_needs_the_source_on_the_field() {
    let program = lowered(json!({"zone":"ex",
        "cost":{"steps":[{"pp":1},{"act_self":true}]},
        "do":[{"life":{"who":"self","delta":1}}]}));
    let mut board = ex_follower(&program);
    let before = exact_authority(&board);
    board
        .activate_internal_card("s", AbilityId(1), PlayerId { seat: 1 })
        .unwrap_err();
    assert_eq!(exact_authority(&board), before);
}
