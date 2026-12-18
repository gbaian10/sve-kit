use super::*;

fn tree(steps: &Value) -> Value {
    let mut tree = fanfare::expanded::spell_tree().clone();
    let mut candidate = tree["cards"]["SD03-005"].take();
    candidate["abilities"][0]["spell"] = json!({
        "targets":[{"bind":"t","from":{"who":"self","zone":"field","kind":"follower"},"n":1}],
        "do":steps
    });
    tree["cards"] = json!({"unit-spell":candidate});
    tree
}

fn discount() -> Value {
    json!({"apply":{"on":{"follow":"moved"},"effect":{"cost_mod":{"when_playing":{"in":"affected"},"delta":-2}},"until":"turn"}})
}

#[test]
fn a_follow_discount_rejects_missing_future_and_non_ex_outputs() {
    for steps in [
        json!([discount()]),
        json!([discount(), {"move":{"ref":"t","to":"ex","result":"moved"}}]),
        json!([{"move":{"ref":"t","to":"cemetery"}}, discount()]),
        json!([{"create":{"token":"unit-token","to":"field","result":"moved"}}, discount()]),
    ] {
        assert!(
            lowerer().lower(&tree(&steps)).is_err(),
            "only an already declared successful EX output can be followed"
        );
    }
}
