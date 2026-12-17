use super::*;
use alloc::collections::BTreeMap;

fn tree(steps: &Value) -> Value {
    let mut tree = fanfare::expanded::spell_tree().clone();
    tree["cards"]["SD03-005"]["abilities"][0]["spell"] = json!({"do":steps});
    tree
}

fn move_success_tree(steps: &Value) -> Value {
    let mut tree = tree(steps);
    let mut candidate = tree["cards"]["SD03-005"].take();
    candidate["abilities"][0]["spell"]["targets"] = json!([
        {"bind":"t","from":{"who":"self","zone":"field","kind":"follower"},"upto":2}
    ]);
    tree["cards"] = json!({"unit-spell":candidate});
    tree
}

fn move_success_steps() -> Value {
    json!([
        {"move":{"ref":"t","to":"ex","result":"moved"}},
        {"if":{"cond":{"did":"moved"},"then":[{"life":{"who":"self","delta":2}}]}}
    ])
}

#[test]
fn move_success_condition_accepts_one_success_in_a_mixed_owner_batch() {
    let programs = lowerer()
        .lower_with_printed_costs(
            &move_success_tree(&move_success_steps()),
            &BTreeMap::from([("unit-spell".to_owned(), Nat(1))]),
        )
        .unwrap();
    let mut initial = setup(1, json!([]));
    initial["players"]["P1"]["leader"]["life"] = json!(10);
    initial["players"]["P1"]["zones"]["field"] = json!([
        {"id":"blocked","card":"unit-follower"},
        {"id":"moved","card":"unit-follower","owner":"P2"}
    ]);
    initial["players"]["P1"]["zones"]["ex"] = json!(
        (0..5)
            .map(|n| json!({"id":format!("ex{n}"),"card":"unit-follower"}))
            .collect::<Vec<_>>()
    );
    let mut game = Game::new(
        catalog(),
        &initial,
        &Value::Null,
        &Value::Null,
        "partial-move-success",
    )
    .unwrap();
    game.load_internal_card("unit-spell", &programs["unit-spell"])
        .unwrap();
    game.load_internal_card("unit-follower", &card(vec![]))
        .unwrap();
    let CardPlay::Awaiting(question) = game.play_internal_card("s", PlayerId { seat: 1 }).unwrap()
    else {
        panic!("targets")
    };
    resolved(
        game.answer_internal_card(question.actor, question.token, Answer::Targets(vec![0, 1]))
            .unwrap(),
    );
    let after = game.projection(View::Referee).unwrap();
    assert_eq!(after["P1"]["leader"]["life"], 12);
    assert_eq!(after["P1"]["field"], json!(["blocked"]));
    assert_eq!(after["P1"]["ex"].as_array().unwrap().len(), 5);
    assert_eq!(after["P2"]["ex"], json!(["moved"]));
}

#[test]
fn boolean_conditions_use_current_pp_and_unfiltered_hidden_counts_without_exposing_cards() {
    let programs = lowerer().lower_with_printed_costs(
        &tree(&json!([{"if":{
            "cond":{"all":[
                {"cmp":{"left":{"resource":{"who":"self","kind":"pp"}},"op":"eq","right":2}},
                {"cmp":{"left":{"count":{"who":"self","zone":"deck"}},"op":"ge","right":1}},
                {"any":[
                    {"not":{"cmp":{"left":{"count":{"who":"opp","zone":"hand"}},"op":"eq","right":0}}},
                    {"cmp":{"left":1,"op":"gt","right":2}}
                ]}
            ]},
            "then":[{"draw":{"n":1}}],
            "else":[{"damage":{"to":{"leaders":"all"},"n":1}}]
        }}])),
        &BTreeMap::from([("SD03-005".to_owned(), Nat(1))]),
    ).unwrap();
    for hidden in [false, true] {
        let (catalog, mut initial) =
            fanfare::fragment_setup(1, "SD03-005", 3, json!([{"id":"drawn","card":"BP01-037"}]));
        initial["players"]["P2"]["zones"]["hand"] = if hidden {
            json!([{"id":"secret","card":"BP01-037"}])
        } else {
            json!([])
        };
        let mut game = Game::new(
            catalog,
            &initial,
            &Value::Null,
            &Value::Null,
            "body-condition",
        )
        .unwrap();
        game.load_internal_card("SD03-005", &programs["SD03-005"])
            .unwrap();
        game.load_internal_card("BP01-037", &card(vec![])).unwrap();
        resolved(game.play_internal_card("s", PlayerId { seat: 1 }).unwrap());
        let state = game.projection(View::Referee).unwrap();
        assert_eq!(
            state["P1"]["hand"],
            if hidden { json!(["drawn"]) } else { json!([]) }
        );
        assert_eq!(state["P2"]["leader"]["life"], if hidden { 20 } else { 19 });
        let public = game.projection(View::P1).unwrap();
        assert!(public["objects"].get("secret").is_none());
    }
}

#[test]
fn conditions_reject_filtered_hidden_counts_and_non_numeric_damage_replacements() {
    for steps in [
        json!([{"if":{"cond":{"cmp":{"left":{"count":{"who":"opp","zone":"hand","kind":"follower"}},"op":"ge","right":1}},"then":[{"draw":{"n":1}}]}}]),
        json!([{"draw":{"n":{"count":{"who":"self","zone":"hand","not_token":true}}}}]),
        json!([{"draw":{"n":{"count":{"who":"self","zone":"deck","token":true}}}}]),
        json!([{"damage":{"to":{"leaders":"all"},"n":1,"instead":[{"if":{"cmp":{"left":1,"op":"eq","right":1}},"to":{"leader":"self"}}]}}]),
        json!([{"damage":{"to":{"leaders":"all"},"n":1,"instead":[
            {"if":{"cmp":{"left":1,"op":"eq","right":1}},"n":2},
            {"if":{"cmp":{"left":1,"op":"eq","right":1}},"n":3}
        ]}}]),
    ] {
        lowerer()
            .lower_with_printed_costs(
                &tree(&steps),
                &BTreeMap::from([("SD03-005".to_owned(), Nat(1))]),
            )
            .unwrap_err();
    }
}

#[test]
fn count_admission_does_not_authorize_hand_objects_as_effect_targets() {
    let hidden = Selector::Zone {
        players: PlayerSet {
            relation: PlayerRelation::Opponents,
            relative_to: PlayerRef::Controller {},
            cardinality: Cardinality {
                minimum: Nat(1),
                maximum: Some(Nat(1)),
            },
            text_quantifier: TextQuantifier::Implicit,
        },
        zone: ZoneKind::Hand,
        view: SelectionView::Current {},
        binding: Binding::new(99, ScopeId(1)),
        predicate: Box::new(Expr::Literal(Bool(true))),
    };
    let program = card(vec![ability(
        1,
        vec![instruction(1, Action::Destroy { objects: hidden })],
    )]);
    let mut game = Game::new(
        catalog(),
        &setup(1, json!([])),
        &Value::Null,
        &Value::Null,
        "hidden-selector",
    )
    .unwrap();
    game.load_internal_card("unit-follower", &program)
        .unwrap_err();
}

#[test]
fn named_existence_admission_keeps_hidden_names_private() {
    for zone_kind in [ZoneKind::Field, ZoneKind::Hand] {
        let binding = Binding::new(99, ScopeId(2));
        let condition = Expr::Compute(Box::new(Predicate::Exists {
            objects: Selector::Zone {
                players: PlayerSet {
                    relation: PlayerRelation::Opponents,
                    relative_to: PlayerRef::Controller {},
                    cardinality: Cardinality {
                        minimum: Nat(0),
                        maximum: None,
                    },
                    text_quantifier: TextQuantifier::Implicit,
                },
                zone: zone_kind,
                view: SelectionView::Current {},
                binding,
                predicate: Box::new(Expr::Compute(Box::new(Predicate::NamesIntersect {
                    left: Expr::Live(Box::new(NamesRead::Names {
                        object: ObjectView::Current {
                            object: Box::new(ObjectOperand::Bound { binding }),
                        },
                    })),
                    right: Expr::Literal(vec![CardName("unit-follower".into())]),
                }))),
            },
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
        let mut game = Game::new(
            catalog(),
            &setup(1, json!([])),
            &Value::Null,
            &Value::Null,
            "named-existence-admission",
        )
        .unwrap();
        let accepted = game.load_internal_card("unit-follower", &program).is_ok();
        assert_eq!(accepted, zone_kind == ZoneKind::Field);
    }
}

#[test]
fn public_exists_condition_rejects_private_zones_and_unsupported_filters() {
    for query in [
        json!({"who":"self","zone":"hand","kind":"follower","other":true}),
        json!({"who":"self","zone":"field","not_trait":"魔法使い","other":true}),
        json!({"who":"self","zone":"field","power_ge":3,"other":true}),
    ] {
        lowerer()
            .lower_with_printed_costs(
                &tree(&json!([{"if":{
                    "cond":{"exists":query},"then":[{"draw":{"n":1}}]
                }}])),
                &BTreeMap::from([("SD03-005".to_owned(), Nat(1))]),
            )
            .unwrap_err();
    }
}

#[test]
fn public_token_counts_filter_identity_owner_and_zone() {
    let (snapshot, keywords, document) = catalog_documents(&json!("1"));
    let snapshot = snapshot
        .lines()
        .map(|line| {
            let mut row: Value = serde_json::from_str(line).unwrap();
            if row["number"] == "unit-amulet" {
                row["faces"][0]["card_type"] = json!("フォロワー・トークン");
                row["faces"][0]["power"] = json!("2");
                row["faces"][0]["hp"] = json!("3");
            }
            row.to_string()
        })
        .collect::<Vec<_>>()
        .join("\n");
    let catalog = Arc::new(
        Catalog::from_fixture_documents(&snapshot, &keywords, &[("unit.yaml".into(), document)])
            .unwrap(),
    );
    for zone in ["field", "ex"] {
        for token in [false, true] {
            let mut count = json!({"count":{"who":"self","zone":zone,"kind":"follower"}});
            count["count"][if token { "token" } else { "not_token" }] = json!(true);
            let mut candidate = move_success_tree(&json!([{"life":{"who":"self","delta":count}}]));
            candidate["cards"]["unit-spell"]["abilities"][0]["spell"]
                .as_object_mut()
                .unwrap()
                .remove("targets");
            let programs = lowerer()
                .lower_with_printed_costs(
                    &candidate,
                    &BTreeMap::from([("unit-spell".to_owned(), Nat(1))]),
                )
                .unwrap();
            let mut initial = setup(1, json!([]));
            initial["players"]["P1"]["leader"]["life"] = json!(10_u8);
            initial["players"]["P1"]["zones"][zone] = json!([
                {"id":"token-one","card":"unit-amulet"},
                {"id":"token-two","card":"unit-amulet"},
                {"id":"ordinary","card":"unit-follower"}
            ]);
            let other_zone = if zone == "field" { "ex" } else { "field" };
            initial["players"]["P1"]["zones"][other_zone] =
                json!([{"id":"other-zone","card":"unit-amulet"}]);
            initial["players"]["P2"]["zones"][zone] = json!([
                {"id":"opponent-one","card":"unit-amulet"},
                {"id":"opponent-two","card":"unit-amulet"}
            ]);
            let mut game = Game::new(
                Arc::clone(&catalog),
                &initial,
                &Value::Null,
                &Value::Null,
                "public-token-count",
            )
            .unwrap();
            game.load_internal_card("unit-spell", &programs["unit-spell"])
                .unwrap();
            for number in ["unit-follower", "unit-amulet"] {
                game.load_internal_card(number, &card(vec![])).unwrap();
            }
            resolved(game.play_internal_card("s", PlayerId { seat: 1 }).unwrap());
            assert_eq!(
                game.projection(View::Referee).unwrap()["P1"]["leader"]["life"],
                if token { 12_u8 } else { 11_u8 }
            );
        }
    }
}

#[test]
fn distinct_counts_never_authorize_hidden_zone_observations() {
    for zone in [ZoneKind::Hand, ZoneKind::Deck] {
        for property in [ObjectProperty::Names, ObjectProperty::Cost] {
            let amount = Expr::Compute(Box::new(IntOperation::FromNat {
                value: Expr::Compute(Box::new(NatOperation::DistinctCount {
                    objects: Selector::Zone {
                        players: PlayerSet {
                            relation: PlayerRelation::Opponents,
                            relative_to: PlayerRef::Controller {},
                            cardinality: Cardinality {
                                minimum: Nat(1),
                                maximum: Some(Nat(1)),
                            },
                            text_quantifier: TextQuantifier::Implicit,
                        },
                        zone,
                        view: SelectionView::Current {},
                        binding: Binding::new(99, ScopeId(1)),
                        predicate: Box::new(Expr::Literal(Bool(true))),
                    },
                    property,
                })),
            }));
            for conditional in [false, true] {
                let value = if conditional {
                    Expr::Compute(Box::new(IntOperation::Conditional {
                        condition: Expr::Compute(Box::new(Predicate::CompareInt {
                            left: amount.clone(),
                            comparison: Comparison::GreaterEqual,
                            right: Expr::Literal(Int(1)),
                        })),
                        then_value: Expr::Literal(Int(1)),
                        else_value: Expr::Literal(Int(0)),
                    }))
                } else {
                    amount.clone()
                };
                let program = card(vec![ability(
                    1,
                    vec![instruction(
                        1,
                        Action::Life {
                            player: PlayerRef::Controller {},
                            change: NumericChange::Add { amount: value },
                        },
                    )],
                )]);
                let mut game = Game::new(
                    catalog(),
                    &setup(1, json!([])),
                    &Value::Null,
                    &Value::Null,
                    "private-distinct",
                )
                .unwrap();
                game.load_internal_card("unit-follower", &program)
                    .unwrap_err();
            }
        }
    }
}

#[test]
fn mode_counts_may_widen_on_one_public_leader_life_threshold() {
    let steps = |threshold: Value| {
        json!([{"choice":{
            "n":1,
            "instead":[{"if":{"leader_life":threshold},"upto":2}],
            "options":[[{"draw":{"n":1}}],[{"life":{"who":"self","delta":1}}]]
        }}])
    };
    let lower = |threshold: Value| {
        lowerer().lower_with_printed_costs(
            &tree(&steps(threshold)),
            &BTreeMap::from([("SD03-005".to_owned(), Nat(1))]),
        )
    };
    for threshold in [
        json!({"who":"self","le":10}),
        json!({"who":"opp","ge":5}),
        json!({"who":"self","eq":1}),
    ] {
        lower(threshold).unwrap();
    }
    for threshold in [json!({"who":"self"}), json!({"who":"self","le":10,"ge":5})] {
        lower(threshold).unwrap_err();
    }
}
