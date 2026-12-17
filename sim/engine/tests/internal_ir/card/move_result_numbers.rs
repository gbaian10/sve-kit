use super::*;
use alloc::collections::BTreeMap;

fn circle(number: &Value) -> Value {
    equipment_played::tree(
        &json!({"fanfare":{"do":[
            {"move":{"top":{"n":1,"who":"self"},"to":"ex","result":"placed"}},
            {"life":{"who":"self","delta":number}}
        ]}}),
        "unit-follower",
    )
}
fn sea(number: &Value) -> Value {
    equipment_played::tree(
        &json!({"spell":{"do":[
            {"look":{"bind":"seen","top":{"n":5,"who":"self"}}},
            {"choose":{"bind":"picked","from":{"in":"seen","kind":"follower","trait":"海洋"},"upto":1}},
            {"move":{"ref":"picked","to":"field","result":"entered"}},
            {"move":{"ref":{"in":"seen","except":{"in":{"objects_of":"entered","view":"before"}}},"to":"deck","position":"bottom","order":"chooser"}},
            {"damage":{"to":{"who":"opp","zone":"field","kind":"follower"},"n":number}}
        ]}}),
        "unit-spell",
    )
}
fn load(tree: &Value, number: &str) {
    let programs = lowerer()
        .lower_with_printed_costs(tree, &BTreeMap::from([("unit-spell".to_owned(), Nat(1))]))
        .unwrap();
    let mut board = Game::new(
        catalog(),
        &setup(1, json!([])),
        &Value::Null,
        &Value::Null,
        "move-result-numbers-preflight",
    )
    .unwrap();
    board.load_internal_card(number, &programs[number]).unwrap();
}
fn sum(name: &str, attr: &str) -> Value {
    json!({"agg":{"of":{"in":{"follow":name}},"attr":attr,"fn":"sum"}})
}

fn activated_circle(number: &Value) -> Value {
    let mut tree = circle(number);
    let entry = &mut tree["cards"]["unit-follower"]["abilities"][0];
    let body = entry.as_object_mut().unwrap().remove("fanfare").unwrap();
    entry["activate"] = json!({"cost":{"pp":0},"do":body["do"]});
    tree
}

#[test]
fn followed_sums_reject_wrong_properties_functions_filters_and_unknown_results() {
    for attr in ["cost", "power", "hp"] {
        assert_eq!(
            lowerer()
                .lower(&circle(&sum("placed", attr)))
                .unwrap_err()
                .code,
            "unsupported_construct"
        );
    }
    for attr in ["cost", "power", "orig_cost"] {
        assert_eq!(
            lowerer()
                .lower(&sea(&sum("entered", attr)))
                .unwrap_err()
                .code,
            "unsupported_construct"
        );
    }
    for function in ["min", "max"] {
        let mut number = sum("placed", "orig_cost");
        number["agg"]["fn"] = json!(function);
        lowerer().lower(&circle(&number)).unwrap_err();
    }
    for of in [
        json!({"in":{"follow":"missing"}}),
        json!({"in":{"objects_of":"placed","view":"before"}}),
        json!({"in":{"follow":"placed"},"kind":"follower"}),
        json!({"in":{"follow":"placed","where":true}}),
    ] {
        lowerer()
            .lower(&circle(
                &json!({"agg":{"of":of,"attr":"orig_cost","fn":"sum"}}),
            ))
            .unwrap_err();
    }
    let mut escaped = activated_circle(&sum("placed", "orig_cost"));
    let steps = &mut escaped["cards"]["unit-follower"]["abilities"][0]["activate"]["do"];
    steps[0] = json!({"optional":{"do":[steps[0].clone()]}});
    lowerer().lower(&escaped).unwrap_err();
    let mut cross = activated_circle(&sum("placed", "orig_cost"));
    let mut second = cross["cards"]["unit-follower"]["abilities"][0].clone();
    second["line"] = json!(2);
    second["activate"]["do"] = json!([{"life":{"who":"self","delta":1}}]);
    cross["cards"]["unit-follower"]["abilities"]
        .as_array_mut()
        .unwrap()
        .push(second);
    lowerer().lower(&cross).unwrap();
    cross["cards"]["unit-follower"]["abilities"][1]["activate"]["do"][0]["life"]["delta"] =
        sum("placed", "orig_cost");
    lowerer().lower(&cross).unwrap_err();
}

#[test]
fn raw_follow_sum_cannot_bypass_native_producer_property_or_wf_guards() {
    let original = lowerer()
        .lower(&activated_circle(&sum("placed", "orig_cost")))
        .unwrap()
        .remove("unit-follower")
        .unwrap();
    for property in [
        NumericProperty::Cost,
        NumericProperty::Attack,
        NumericProperty::Life,
        NumericProperty::Count,
    ] {
        let mut raw = original.card().clone();
        for step in &mut raw.abilities[0].node.body.as_mut().unwrap().steps {
            if let Node::Instruction { instruction } = &mut step.node
                && let Action::Life {
                    change:
                        NumericChange::Add {
                            amount: Expr::Compute(operation),
                        },
                    ..
                } = &mut instruction.action
                && let IntOperation::Sum {
                    property: actual, ..
                } = operation.as_mut()
            {
                *actual = property;
            }
        }
        let checked = WellFormedCardProgram::check(raw).unwrap();
        let mut board = Game::new(
            catalog(),
            &setup(1, json!([])),
            &Value::Null,
            &Value::Null,
            "raw-follow-rejection",
        )
        .unwrap();
        board
            .load_internal_card("unit-follower", &checked)
            .unwrap_err();
    }
}

#[test]
fn search_and_token_outputs_do_not_authorize_followed_sums() {
    for producer in [
        json!({"search":{"sel":{"who":"self","zone":"deck","kind":"follower"},"n":1,"to":"ex","result":"placed"}}),
        json!({"create":{"token":"unit-token","to":"ex","n":1,"result":"placed"}}),
    ] {
        let mut input = activated_circle(&sum("placed", "orig_cost"));
        input["cards"]["unit-follower"]["abilities"][0]["activate"]["do"][0] = producer;
        let mut prefix = input.clone();
        prefix["cards"]["unit-follower"]["abilities"][0]["activate"]["do"]
            .as_array_mut()
            .unwrap()
            .truncate(1);
        lowerer().lower(&prefix).unwrap();
        assert_eq!(
            lowerer().lower(&input).unwrap_err().code,
            "unsupported_construct"
        );
    }
}

#[test]
fn raw_follow_permission_kind_unknown_receipts_and_non_deck_producers_stay_closed() {
    let original = lowerer()
        .lower(&activated_circle(&sum("placed", "orig_cost")))
        .unwrap()
        .remove("unit-follower")
        .unwrap();
    for case in 0_u8..6 {
        let mut raw = original.card().clone();
        for step in &mut raw.abilities[0].node.body.as_mut().unwrap().steps {
            if let Node::Instruction { instruction } = &mut step.node {
                if case == 5
                    && let Action::Move { movement, .. } = &mut instruction.action
                {
                    movement.to = MoveDestination::Owners {
                        zone: OwnerZone::Cemetery,
                    };
                }
                if let Action::Life {
                    change:
                        NumericChange::Add {
                            amount: Expr::Compute(operation),
                        },
                    ..
                } = &mut instruction.action
                    && let IntOperation::Sum {
                        objects:
                            Selector::MoveAfter {
                                receipt,
                                permission,
                            },
                        ..
                    } = operation.as_mut()
                {
                    match case {
                        0 => {
                            *permission = FollowPermission::TriggerExplicitReference {
                                event: EventContext::Trigger {},
                            }
                        }
                        1 => {
                            *permission = FollowPermission::RuleCarry {
                                rule: RuleCarry::ExToResolutionEffect,
                            }
                        }
                        2 => {
                            *receipt = MovementReceipt::Search {
                                receipt: ReceiptReference::new(ReceiptId(1)),
                            }
                        }
                        3 => {
                            *receipt = MovementReceipt::Move {
                                receipt: ReceiptReference::new(ReceiptId(999_999)),
                            }
                        }
                        4 => {
                            *receipt = MovementReceipt::Banish {
                                receipt: ReceiptReference::new(ReceiptId(1)),
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        if let Ok(checked) = WellFormedCardProgram::check(raw) {
            let mut board = Game::new(
                catalog(),
                &setup(1, json!([])),
                &Value::Null,
                &Value::Null,
                "raw-follow-guard",
            )
            .unwrap();
            board
                .load_internal_card("unit-follower", &checked)
                .unwrap_err();
        }
    }
}

#[test]
fn ex_result_cost_set_keeps_invalid_values_and_positive_deltas_closed() {
    let with = |effect: Value| {
        let mut tree = circle(&json!(1));
        tree["cards"]["unit-follower"]["abilities"][0]["fanfare"]["do"][1] = json!({"apply":{
            "on":{"follow":"placed"},
            "effect":{"cost_mod":effect},
            "until":"turn"
        }});
        tree
    };
    load(
        &with(json!({"when_playing":{"in":"affected"},"set":0})),
        "unit-follower",
    );
    for rejected in [
        json!({"when_playing":{"in":"affected"},"set":-1}),
        json!({"when_playing":{"in":"affected"},"set":0,"delta":-1}),
        json!({"when_playing":{"in":"affected"},"set":0,"next_only":true}),
    ] {
        lowerer().lower(&with(rejected)).unwrap_err();
    }
    let programs = lowerer()
        .lower(&with(json!({"when_playing":{"in":"affected"},"delta":1})))
        .unwrap();
    let mut board = Game::new(
        catalog(),
        &setup(1, json!([])),
        &Value::Null,
        &Value::Null,
        "ex-result-positive-cost-guard",
    )
    .unwrap();
    board
        .load_internal_card("unit-follower", &programs["unit-follower"])
        .unwrap_err();
}
