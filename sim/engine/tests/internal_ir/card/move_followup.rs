use super::*;

fn tree(from_deck: bool) -> Value {
    let mut tree = fanfare::expanded::tree().clone();
    let mut source = tree["cards"]["BP01-041"].clone();
    source["abilities"][0]["activate"] = if from_deck {
        json!({"cost":{"pp":0},"do":[
            {"search":{"sel":{"who":"self","zone":"deck","kind":"follower"},"n":1,"to":"field","result":"entered"}},
            {"buff":{"on":{"follow":"entered"},"power":1,"hp":1}},
            {"buff":{"on":"this","power":1,"hp":1}}
        ]})
    } else {
        json!({"cost":{"pp":0},"targets":[
            {"bind":"recipient","from":{"who":"self","zone":"cemetery","kind":"follower"},"n":1}
        ],"do":[
            {"move":{"ref":"recipient","to":"field","result":"entered"}},
            {"buff":{"on":{"follow":"entered"},"power":1,"hp":1}},
            {"buff":{"on":"this","power":1,"hp":1}}
        ]})
    };
    tree["cards"] = json!({"unit-follower":source});
    tree
}

fn reject_follow_at(input: &Value, index: usize, label: &str) {
    let mut prefix = input.clone();
    prefix["cards"]["unit-follower"]["abilities"][0]["activate"]["do"]
        .as_array_mut()
        .unwrap()
        .truncate(index);
    lowerer()
        .lower(&prefix)
        .unwrap_or_else(|error| panic!("{label} producer: {error}"));
    let error = lowerer().lower(input).unwrap_err();
    assert_eq!(
        error.code, "unsupported_construct",
        "{label}: the follow capability is not authorized"
    );
    assert!(
        error.path.ends_with(&format!("/do/{index}")),
        "{label}: the unsupported step is the consumer, not its valid producer: {}",
        error.path
    );
}

#[test]
fn numeric_follow_rejects_hidden_destinations_unknown_names_and_escaped_bindings() {
    for destination in ["hand", "cemetery", "deck"] {
        let mut input = tree(true);
        let mut movement =
            json!({"move":{"ref":{"in":"seen"},"to":destination,"result":"entered"}});
        if destination == "deck" {
            movement["move"]["position"] = json!("bottom");
            movement["move"]["order"] = json!("chooser");
        }
        input["cards"]["unit-follower"]["abilities"][0]["activate"]["do"] = json!([
            {"look":{"bind":"seen","top":{"who":"self","n":1}}},
            movement,
            {"buff":{"on":{"follow":"entered"},"power":1}}
        ]);
        let index = if destination == "hand" {
            input["cards"]["unit-follower"]["abilities"][0]["activate"]["do"] = json!([
                {"look":{"bind":"seen","top":{"who":"self","n":1}}},
                {"choose":{"bind":"picked","from":{"in":"seen","kind":"follower"},"may":true,"n":1}},
                {"move":{"ref":"picked","to":"hand","result":"entered"}},
                {"buff":{"on":{"follow":"entered"},"power":1}}
            ]);
            3
        } else {
            2
        };
        reject_follow_at(&input, index, destination);
    }
    let mut unknown = tree(false);
    unknown["cards"]["unit-follower"]["abilities"][0]["activate"]["do"][1]["buff"]["on"] =
        json!({"follow":"unknown"});
    reject_follow_at(&unknown, 1, "unknown name");
    let mut escaped = tree(false);
    let steps = &mut escaped["cards"]["unit-follower"]["abilities"][0]["activate"]["do"];
    let movement = steps[0].clone();
    steps[0] = json!({"optional":{"do":[movement]}});
    reject_follow_at(&escaped, 1, "escaped optional result");
}

#[test]
fn moving_a_follower_chosen_during_resolution_does_not_authorize_effect_evolution() {
    let mut input = tree(false);
    let activation = &mut input["cards"]["unit-follower"]["abilities"][0]["activate"];
    let choice = activation
        .as_object_mut()
        .unwrap()
        .remove("targets")
        .unwrap()[0]
        .clone();
    let steps = activation["do"].as_array_mut().unwrap();
    steps[1] = json!({"evolve":{"ref":{"follow":"entered"}}});
    steps.insert(0, json!({"choose":choice}));
    reject_follow_at(&input, 2, "resolution choice does not authorize evolution");
}

#[test]
fn field_entry_numeric_follow_does_not_authorize_unrelated_object_actions() {
    let mut input = tree(false);
    input["cards"]["unit-follower"]["abilities"][0]["activate"]["do"][1] =
        json!({"destroy":{"follow":"entered"}});
    reject_follow_at(&input, 1, "numeric follow does not authorize destroy");
}
