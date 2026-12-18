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
fn selected_conditions_reject_unbound_names_observations_and_foreign_zone_fields() {
    for query in [
        json!({"in":"unknown","trait":"竜族"}),
        json!({"in":"picked","who":"opp","trait":"竜族"}),
        json!({"in":"picked","zone":"hand","trait":"竜族"}),
        json!({"who":"opp","zone":"hand","name_contains":"unit"}),
    ] {
        lowerer()
            .lower_with_printed_costs(
                &tree(json!({"exists":query}), json!([])),
                &BTreeMap::from([("unit-spell".to_owned(), Nat(1))]),
            )
            .unwrap_err();
    }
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

#[test]
fn source_posture_condition_is_bound_to_the_current_ability_holder() {
    let condition = Expr::Compute(Box::new(Predicate::PostureEquals {
        left: Expr::Live(Box::new(PostureRead::Posture {
            object: ObjectView::Current {
                object: Box::new(ObjectOperand::SourceHolder {}),
            },
        })),
        right: Expr::Literal(Posture::Standing),
    }));
    let program = card(vec![ability(
        1,
        vec![node(Node::Control {
            control: Control::If {
                condition,
                then_body: Program {
                    scope: ScopeId(3),
                    steps: vec![draw(1, 1)],
                },
                else_body: None,
            },
        })],
    )]);
    for acted in [false, true] {
        let mut game = position_with_state(1, &program, &json!({"acted":acted}));
        activate(&mut game, 1);
        let state = game.projection(View::Referee).unwrap();
        assert_eq!(
            state["P1"]["hand"],
            if acted { json!([]) } else { json!(["d"]) }
        );
        assert_eq!(
            state["P1"]["deck"],
            if acted { json!(["d"]) } else { json!([]) }
        );
    }
}

#[test]
fn keyword_filtered_buff_uses_effective_abilities_and_the_controller() {
    let spell=lowerer().lower_with_printed_costs(&equipment_played::tree(&json!({"spell":{"do":[
        {"buff":{"on":{"who":"self","zone":"field","kind":"follower","keyword":"ward"},"power":1,"hp":2}}
    ]}}),"unit-spell"),&BTreeMap::from([("unit-spell".to_owned(),Nat(1))])).unwrap().remove("unit-spell").unwrap();
    let ward = lowerer()
        .lower(&equipment_played::tree(
            &json!({"static":{"effects":[{"grant":{"keywords":["ward"]}}]}}),
            "unit-follower",
        ))
        .unwrap()
        .remove("unit-follower")
        .unwrap();
    let mut initial = setup(1, json!([]));
    initial["players"]["P1"]["zones"]["field"] = json!([
        {"id":"ward","card":"unit-follower"},
        {"id":"muted","card":"unit-follower","state":{"silenced":true}}
    ]);
    let mut game = Game::new(
        static_keywords::keyword_catalog(),
        &initial,
        &Value::Null,
        &Value::Null,
        "keyword-buff",
    )
    .unwrap();
    game.load_internal_card("unit-spell", &spell).unwrap();
    game.load_internal_card("unit-follower", &ward).unwrap();
    resolved(game.play_internal_card("s", PlayerId { seat: 1 }).unwrap());
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(state["objects"]["ward"]["power"], 3_u8);
    assert_eq!(state["objects"]["ward"]["hp"], 5_u8);
    for object in ["muted", "f"] {
        assert_eq!(state["objects"][object]["power"], 2_u8);
        assert_eq!(state["objects"][object]["hp"], 3_u8);
    }
}
