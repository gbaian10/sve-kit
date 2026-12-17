use super::*;
use sve_engine::EngineFailure;

fn input() -> Value {
    let mut document = fanfare::expanded::tree().clone();
    let mut source = document["cards"]["BP01-041"].clone();
    source["abilities"][0]["activate"] = json!({"cost":{"pp":1_u8},"do":[
        {"move":{"top":{"who":"self","n":2_u8},"to":"cemetery","result":"milled"}},
        {"if":{"cond":{"cmp":{"left":{"distinct_orig_costs":{"in":{"objects_of":"milled","view":"before"}}},"op":"eq","right":1_u8}},"then":[{"life":{"who":"self","delta":1_u8}}]}}
    ]});
    document["cards"] = json!({"unit-follower":source});
    document
}

#[test]
fn receipt_cost_equality_keeps_other_receipts_projections_filters_and_sources_closed() {
    let mut baseline = input();
    baseline["cards"]["unit-follower"]["abilities"][0]["activate"]["do"][1] =
        json!({"life":{"who":"self","delta":1_u8}});
    lowerer().lower(&baseline).unwrap();
    for mutation in 0..6 {
        let mut tree = input();
        let body = &mut tree["cards"]["unit-follower"]["abilities"][0]["activate"]["do"];
        match mutation {
            0 => body[0]["move"]["to"] = json!("ex"),
            1 => body[0]["move"]["top"]["who"] = json!("opp"),
            2 => {
                body[1]["if"]["cond"]["cmp"]["left"]["distinct_orig_costs"]["in"]["view"] =
                    json!("after");
            }
            3 => {
                body[1]["if"]["cond"]["cmp"]["left"]["distinct_orig_costs"]["trait"] =
                    json!("学院");
            }
            4 => {
                body[1]["if"]["cond"]["cmp"]["left"]["distinct_orig_costs"]["in"]["objects_of"] =
                    json!("unbound");
            }
            _ => body.as_array_mut().unwrap().swap(0, 1),
        }
        lowerer().lower(&tree).unwrap_err();
    }
}

#[test]
fn raw_receipt_cost_count_cannot_use_an_ex_producer() {
    let programs = lowerer().lower(&input()).unwrap();
    let mut raw = programs["unit-follower"].card().clone();
    let Node::Instruction { instruction } =
        &mut raw.abilities[0].node.body.as_mut().unwrap().steps[0].node
    else {
        panic!("milled receipt producer")
    };
    let Action::Move { movement, .. } = &mut instruction.action else {
        panic!("printed deck movement")
    };
    movement.to = MoveDestination::Owners {
        zone: OwnerZone::Ex,
    };
    let program = WellFormedCardProgram::check(raw).unwrap();
    let mut board = Game::new(
        catalog(),
        &setup(1, json!([])),
        &Value::Null,
        &Value::Null,
        "forged-receipt-cost-producer",
    )
    .unwrap();
    let error = board
        .load_internal_card("unit-follower", &program)
        .unwrap_err();
    assert!(
        matches!(error, EngineFailure::Unsupported(message) if message.contains("deck-to-cemetery producer")),
        "an otherwise valid move to EX cannot authorize the new cost comparison"
    );
}
