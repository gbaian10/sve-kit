//! D02 quantity fragments exercise consumers without admitting additional cards.
use super::*;

#[test]
fn bp21_007_modify_fragment_carries_the_ex_layer_through_formal_play() {
    let tree = equipment_played::tree(
        &json!({"activate":{"cost":{"pp":0},"do":[
            {"buff":{"on":{"who":"self","zone":"ex","kind":"follower"},"power":{"plus":[1,1]},"hp":2}}
        ]}}),
        "unit-follower",
    );
    let program = lowerer()
        .lower(&tree)
        .unwrap()
        .remove("unit-follower")
        .unwrap();
    let mut initial = setup(1, json!([]));
    initial["players"]["P1"]["pp"] = json!({"current":10,"max":10});
    initial["players"]["P1"]["zones"]["hand"] = json!([]);
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"s","card":"unit-follower"}]);
    initial["players"]["P1"]["zones"]["ex"] = json!([{"id":"t","card":"unit-follower"}]);
    let mut game = Game::new(
        catalog(),
        &initial,
        &Value::Null,
        &Value::Null,
        "EX-modify-fragment",
    )
    .unwrap();
    game.load_internal_card("unit-follower", &program).unwrap();
    resolved(
        game.activate_internal_card(
            "s",
            program.card().abilities[0].node.id,
            PlayerId { seat: 1 },
        )
        .unwrap(),
    );
    let before = game.projection(View::Referee).unwrap();
    assert_eq!(before["objects"]["t"]["power"], 4);
    assert_eq!(before["objects"]["t"]["hp"], 5);
    game.resume_internal_card().unwrap();
    assert!(matches!(
        game.play_internal_card("t", PlayerId { seat: 1 }).unwrap(),
        CardPlay::Entered(_)
    ));
    let after = game.projection(View::Referee).unwrap();
    assert_eq!(after["objects"]["t"]["power"], 4);
    assert_eq!(after["objects"]["t"]["hp"], 5);
    assert!(
        after["objects"]["t"]["generation"].as_u64().unwrap()
            > before["objects"]["t"]["generation"].as_u64().unwrap()
    );
    assert_eq!(after["P1"]["ex"], json!([]));
    assert_eq!(after["P1"]["pp"]["current"], 9);
    assert_eq!(after["objects"]["s"]["power"], 2);
}
