use super::*;
use alloc::collections::BTreeMap;
use sve_engine::game::internal::InputDomain;

fn tree(condition: Value, targets: Value) -> Value {
    let has_targets = !targets.as_array().unwrap().is_empty();
    let mut tree = fanfare::expanded::spell_tree().clone();
    let mut entry = tree["cards"]["SD03-005"].take();
    entry["abilities"][0]["spell"] = json!({"do":[
        {"if":{"then":[{"damage":{"to":{"leader":"opp"},"n":4}}],
            "else":[{"damage":{"to":{"leader":"opp"},"n":3}}]}}
    ]});
    entry["abilities"][0]["spell"]["do"][0]["if"]["cond"] = condition;
    if has_targets {
        entry["abilities"][0]["spell"]["targets"] = targets;
    }
    tree["cards"] = json!({"unit-spell":entry});
    tree
}

#[test]
fn selected_condition_does_not_follow_a_target_into_hidden_hand_generation() {
    let mut candidate = tree(
        json!({"exists":{"in":"picked","name":"unit-follower"}}),
        json!([
            {"bind":"picked","from":{"who":"opp","zone":"field","kind":"follower"},"n":1}
        ]),
    );
    candidate["cards"]["unit-spell"]["abilities"][0]["spell"]["do"]
        .as_array_mut()
        .unwrap()
        .insert(0, json!({"move":{"ref":"picked","to":"hand"}}));
    let programs = lowerer()
        .lower_with_printed_costs(
            &candidate,
            &BTreeMap::from([("unit-spell".to_owned(), Nat(1))]),
        )
        .unwrap();
    let mut game = Game::new(
        catalog(),
        &setup(1, json!([])),
        &Value::Null,
        &Value::Null,
        "departed-selected",
    )
    .unwrap();
    game.load_internal_card("unit-spell", &programs["unit-spell"])
        .unwrap();
    game.load_internal_card("unit-follower", &card(vec![]))
        .unwrap();
    let CardPlay::Awaiting(q) = game.play_internal_card("s", PlayerId { seat: 1 }).unwrap() else {
        panic!("target")
    };
    let InputDomain::Targets(domain) = &q.domain else {
        panic!("targets")
    };
    resolved(
        game.answer_internal_card(
            q.actor,
            q.token,
            Answer::Targets(vec![domain.members[0].handle]),
        )
        .unwrap(),
    );
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(state["P2"]["hand"], json!(["f"]));
    assert_eq!(state["P2"]["leader"]["life"], 17);
    assert!(
        game.projection(View::P1).unwrap()["objects"]
            .get("f")
            .is_none()
    );
}

#[test]
fn selected_conditions_do_not_authorize_a_private_look_choice() {
    let mut candidate = tree(
        json!({"exists":{"in":"picked","name":"unit-follower"}}),
        json!([]),
    );
    let steps = candidate["cards"]["unit-spell"]["abilities"][0]["spell"]["do"]
        .as_array_mut()
        .unwrap();
    steps.insert(
        0,
        json!({"look":{"top":{"who":"self","n":1},"bind":"seen"}}),
    );
    steps.insert(
        1,
        json!({"choose":{"bind":"picked","from":{"in":"seen","kind":"follower"},"n":1,"may":true}}),
    );
    let costs = BTreeMap::from([("unit-spell".to_owned(), Nat(1))]);
    let mut allowed = candidate.clone();
    allowed["cards"]["unit-spell"]["abilities"][0]["spell"]["do"][2]["if"]["cond"] =
        json!({"cmp":{"left":1,"op":"eq","right":1}});
    lowerer()
        .lower_with_printed_costs(&allowed, &costs)
        .unwrap();
    assert_eq!(
        lowerer()
            .lower_with_printed_costs(&candidate, &costs)
            .err()
            .unwrap()
            .code,
        "unsupported_construct"
    );
}
