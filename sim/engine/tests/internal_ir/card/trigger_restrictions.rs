use super::*;

fn tree() -> Value {
    let mut tree = evolution_linked_movement::tree(&[
        ("fanfare", json!({"do":[{"life":{"who":"self","delta":1}}]})),
        (
            "auto",
            json!({"on":{"enter_field":{"ref":"this"}},"do":[{"life":{"who":"self","delta":2}}]}),
        ),
    ]);
    tree["cards"]["unit-amulet"] = tree["cards"]["unit-follower"].clone();
    let mut aura = tree["cards"]["unit-follower"].clone();
    let mut entry = aura["abilities"][0].clone();
    entry.as_object_mut().unwrap().remove("fanfare");
    entry["static"] =
        json!({"effects":[{"no_trigger":{"who":"opp","kinds":["fanfare","evolve_time"]}}]});
    aura["abilities"] = json!([entry]);
    tree["cards"]["unit-other-follower"] = aura;
    tree
}

#[test]
fn trigger_permission_keeps_other_subjects_keywords_conditions_and_zones_closed() {
    for (pointer, value) in [
        ("/who", json!("self")),
        ("/kinds", json!(["lastword"])),
        ("/kinds", json!(["attack_time"])),
    ] {
        let mut input = tree();
        *input["cards"]["unit-other-follower"]["abilities"][0]["static"]["effects"][0]["no_trigger"].pointer_mut(pointer).unwrap() = value;
        lowerer().lower(&input).unwrap_err();
    }
    for (key, value) in [
        ("while", json!({"during":{"turn":"self"}})),
        ("zone", json!("cemetery")),
    ] {
        let mut input = tree();
        input["cards"]["unit-other-follower"]["abilities"][0]["static"][key] = value;
        lowerer().lower(&input).unwrap_err();
    }
    let programs = lowerer().lower(&tree()).unwrap();
    let mut raw = programs["unit-other-follower"].card().clone();
    let Effect::Permission { polarity, .. } = &mut raw.abilities[0].node.declarations[0] else {
        panic!("permission declaration")
    };
    *polarity = Polarity::Allow;
    WellFormedCardProgram::check(raw).unwrap_err();
}
