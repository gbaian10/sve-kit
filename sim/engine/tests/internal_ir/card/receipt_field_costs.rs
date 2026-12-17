use super::*;
use sve_engine::EngineFailure;

fn input() -> Value {
    let mut document = fanfare::expanded::tree().clone();
    let mut source = document["cards"]["BP01-041"].clone();
    source["abilities"][0]["activate"] = json!({"cost":{"pp":0},"do":[
        {"move":{"ref":{"who":"self","zone":"field","kind":"follower","trait":"機械","orig_cost_ge":6,"other":true},"to":"cemetery","result":"sent"}},
        {"if":{"cond":{"cmp":{"left":{"count":{"in":{"objects_of":"sent","view":"before"},"orig_cost_eq":6}},"op":"gt","right":0}},"then":[{"life":{"who":"self","delta":1}}]}},
        {"if":{"cond":{"cmp":{"left":{"count":{"in":{"objects_of":"sent","view":"before"},"orig_cost_eq":7}},"op":"gt","right":0}},"then":[{"damage":{"to":{"leaders":"opponents"},"n":4}}]}}
    ]});
    document["cards"] = json!({"unit-follower":source});
    document
}

fn printed(token: bool) -> Arc<Catalog> {
    let (snapshot, keywords, document) = catalog_documents(&json!("1"));
    let snapshot = snapshot
        .lines()
        .map(|line| {
            let mut row: Value = serde_json::from_str(line).unwrap();
            let (cost, kind) = match row["number"].as_str().unwrap() {
                "unit-follower" => ("6", "フォロワー"),
                "unit-spell" => (
                    "7",
                    if token {
                        "フォロワー・トークン"
                    } else {
                        "フォロワー"
                    },
                ),
                _ => ("5", "フォロワー"),
            };
            row["faces"][0]["cost"] = json!(cost);
            row["faces"][0]["card_type"] = json!(kind);
            row["faces"][0]["power"] = json!("2");
            row["faces"][0]["hp"] = json!("8");
            row["faces"][0]["traits"] = json!(["機械"]);
            row.to_string()
        })
        .collect::<Vec<_>>()
        .join("\n");
    Arc::new(
        Catalog::from_fixture_documents(&snapshot, &keywords, &[("unit.yaml".into(), document)])
            .unwrap(),
    )
}

#[test]
fn author_field_receipts_do_not_grant_unretained_characteristics_or_other_destinations() {
    for change in 0..5 {
        let mut document = input();
        let body = &mut document["cards"]["unit-follower"]["abilities"][0]["activate"]["do"];
        match change {
            0 => body[0]["move"]["to"] = json!("hand"),
            1 => body[0]["move"]["ref"]["who"] = json!("opp"),
            2 => body[1]["if"]["cond"]["cmp"]["left"]["count"]["in"]["view"] = json!("after"),
            3 => body[1]["if"]["cond"]["cmp"]["left"]["count"]["trait"] = json!("機械"),
            _ => {
                body[1]["if"]["cond"]["cmp"]["left"]["count"]["in"]["objects_of"] =
                    json!("foreign");
            }
        }
        lowerer().lower(&document).unwrap_err();
    }
}

#[test]
fn raw_field_receipts_need_the_checked_source_destination_and_original_before_view() {
    let original = lowerer().lower(&input()).unwrap()["unit-follower"]
        .card()
        .clone();
    for change in 0..4 {
        let mut raw = original.clone();
        if change < 3 {
            let Node::Instruction { instruction } =
                &mut raw.abilities[0].node.body.as_mut().unwrap().steps[0].node
            else {
                panic!("move")
            };
            let Action::Move {
                movement, objects, ..
            } = &mut instruction.action
            else {
                panic!("move")
            };
            if change == 0 {
                movement.to = MoveDestination::Owners {
                    zone: OwnerZone::Hand,
                };
            } else {
                let Selector::Difference { input, .. } = objects else {
                    panic!("other")
                };
                let Selector::Zone { players, zone, .. } = input.as_mut() else {
                    panic!("field")
                };
                if change == 1 {
                    players.relation = PlayerRelation::Opponents;
                } else {
                    *zone = ZoneKind::Ex;
                }
            }
        } else {
            let Node::Control {
                control:
                    Control::If {
                        condition: Expr::Compute(predicate),
                        ..
                    },
            } = &mut raw.abilities[0].node.body.as_mut().unwrap().steps[1].node
            else {
                panic!("condition")
            };
            let Predicate::ReceiptAny { projection, .. } = predicate.as_mut() else {
                panic!("receipt")
            };
            *projection = MemberProjection::After;
        }
        if change == 3 {
            WellFormedCardProgram::check(raw).unwrap_err();
            continue;
        }
        let program = WellFormedCardProgram::check(raw).unwrap();
        let mut game = Game::new(
            printed(false),
            &setup(1, json!([])),
            &Value::Null,
            &Value::Null,
            "raw-field-receipt",
        )
        .unwrap();
        let error = game
            .load_internal_card("unit-follower", &program)
            .unwrap_err();
        assert!(
            matches!(error, EngineFailure::Unsupported(_)),
            "a valid raw program still needs the matching backend producer authority"
        );
    }
}
