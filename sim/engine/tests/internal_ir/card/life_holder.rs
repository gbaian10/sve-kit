use super::*;

fn tree(body: &Value) -> Value {
    let mut expanded = fanfare::expanded::tree().clone();
    expanded["cards"]["BP08-038"]["abilities"][0]["fanfare"] = body.clone();
    expanded["cards"] = json!({"unit-follower":expanded["cards"]["BP08-038"]});
    expanded
}

fn rejected(body: &Value) {
    lowerer().lower(&tree(body)).unwrap_err();
}

#[test]
fn life_holders_stay_closed_where_no_card_needs_them() {
    let target =
        json!([{"bind":"victim","from":{"who":"opp","zone":"field","kind":"follower"},"n":1}]);
    for body in [
        json!({"do":[{"life":{"who":"opp","delta":3}}]}),
        json!({"do":[{"life":{"who":"opponents","delta":3}}]}),
        json!({"targets":target,"do":[{"set_life":{"who":{"master_of":"victim"},"n":6}}]}),
        json!({"do":[{"life":{"who":{"master_of":"unbound"},"delta":3}}]}),
    ] {
        rejected(&body);
    }
}
