use super::*;
use alloc::collections::BTreeMap;

fn tree(steps: &Value) -> Value {
    let mut tree = fanfare::expanded::spell_tree().clone();
    tree["cards"]["SD03-005"]["abilities"][0]["spell"] = json!({
        "targets":[{"bind":"t","from":{"who":"opp","zone":"field","kind":"follower"},"n":1}],
        "do":steps
    });
    tree
}

#[test]
fn bounce_rejects_hidden_follow_and_wrong_zones_before_execution() {
    for movement in [
        json!({"ref":"t","to":"hand","result":"secret"}),
        json!({"ref":{"follow":"secret"},"to":"hand"}),
        json!({"ref":{"who":"opp","zone":"hand"},"to":"hand"}),
        json!({"ref":"t","to":"hand","position":"top"}),
        json!({"ref":{"in":"looked"},"to":"hand"}),
    ] {
        let result = lowerer().lower_with_printed_costs(
            &tree(&json!([{"move":movement.clone()}])),
            &BTreeMap::from([("SD03-005".to_owned(), Nat(1))]),
        );
        assert!(result.is_err(), "accepted unsupported move: {movement}");
    }
}

#[test]
fn public_cemetery_moves_reject_hidden_sources_and_unimplemented_receipts() {
    for movement in [
        json!({"ref":{"who":"self","zone":"hand"},"to":"cemetery"}),
        json!({"ref":"t","to":"cemetery","result":"moved"}),
        json!({"ref":"t","to":"cemetery","position":"top"}),
    ] {
        lowerer()
            .lower_with_printed_costs(
                &tree(&json!([{"move":movement}])),
                &BTreeMap::from([("SD03-005".to_owned(), Nat(1))]),
            )
            .unwrap_err();
    }
}

#[test]
fn authored_constant_set_arithmetic_reaches_the_shared_numeric_plan() {
    let mut tree = fanfare::expanded::tree().clone();
    let mut entry = tree["cards"]["BP08-038"]["abilities"][0].clone();
    entry.as_object_mut().unwrap().remove("fanfare");
    entry["activate"] = json!({"cost":{"pp":0},"do":[
        {"set_stat":{"on":"this","power":{"plus":[1,1]},"hp":{"minus":[5,1]}}}
    ]});
    let meta = tree["cards"]["BP08-038"]["meta"].clone();
    tree["cards"] = json!({"unit-follower":{"meta":meta,"abilities":[entry]}});
    let programs = lowerer().lower(&tree).unwrap();
    let mut board = position_with_card(1, &programs["unit-follower"]);
    let result = activate(&mut board, 1);
    assert!(result.progress.complete);
    let view = board.projection(View::Referee).unwrap();
    assert_eq!(view["objects"]["s"]["power"], 2);
    assert_eq!(view["objects"]["s"]["hp"], 4);
    assert_eq!(view["objects"]["s"]["damage"], 0);
}
