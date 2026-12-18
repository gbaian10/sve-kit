use super::*;

fn tree(query: &Value) -> Value {
    let mut tree = fanfare::expanded::tree().clone();
    let mut entry = tree["cards"]["BP08-038"]["abilities"][0].clone();
    entry.as_object_mut().unwrap().remove("fanfare");
    entry["activate"] = json!({"cost":{"pp":0},"do":[
        {"choose":{"bind":"returned","from":query,"n":1}},
        {"move":{"ref":"returned","to":"hand"}}
    ]});
    let meta = tree["cards"]["BP08-038"]["meta"].clone();
    tree["cards"] = json!({"unit-follower":{"meta":meta,"abilities":[entry]}});
    tree
}

#[test]
fn cemetery_recovery_keeps_foreign_owners_and_hand_origins_closed() {
    for query in [
        // Choosing a hand card does not grant arbitrary hidden-zone recovery.
        json!({"who":"self","zone":"hand"}),
        json!({"who":"opp","zone":"cemetery"}),
        json!({"who":"all","zone":"cemetery"}),
        json!({"who":"self","zone":"cemetery","kind":"follower","leader_or":true}),
    ] {
        lowerer().lower(&tree(&query)).unwrap_err();
    }
}
