use super::*;

fn tree(on: &str, who: &str) -> Value {
    let mut tree = fanfare::expanded::tree().clone();
    let mut definition = tree["cards"]["BP08-038"].clone();
    let mut header = definition["abilities"][0].clone();
    header.as_object_mut().unwrap().remove("fanfare");
    header["static"] = json!({"effects":[{"cannot":{"what":"stand","on":on,"during":{"phase":"start","who":who,"cause":"rule"}}}]});
    definition["abilities"] = json!([header]);
    tree["cards"] = json!({"unit-follower":definition});
    tree
}

#[test]
fn permanent_stand_restriction_rejects_other_players_affected_and_extra_conditions() {
    for (on, who) in [("affected", "self"), ("this", "opp")] {
        lowerer().lower(&tree(on, who)).unwrap_err();
    }
    let mut conditional = tree("this", "self");
    conditional["cards"]["unit-follower"]["abilities"][0]["static"]["while"] =
        json!({"awakened":true});
    lowerer().lower(&conditional).unwrap_err();
}
