use super::*;

fn tree() -> Value {
    equipment_played::tree(
        &json!({"static":{"effects":[
            {"if":{"cond":{"awakened":true},"then":[{"grant":{"keywords":["storm"]}}]}},
            {"if":{"cond":{"leader_life":{"who":"self","le":19}},"then":[{"grant":{"keywords":["bane"]}}]}}
        ]}}),
        "unit-follower",
    )
}

fn program(tree: &Value) -> WellFormedCardProgram {
    lowerer()
        .lower(tree)
        .unwrap()
        .remove("unit-follower")
        .unwrap()
}

#[test]
fn conditional_grants_reject_private_reads_in_author_and_raw_ir() {
    let mut input = tree();
    input["cards"]["unit-follower"]["abilities"][0]["static"]["effects"][0]["if"]["cond"] = json!({
        "cmp":{"left":{"count":{"who":"opp","zone":"hand","name":"private-card"}},"op":"ge","right":1}
    });
    lowerer().lower(&input).unwrap_err();

    let mut raw = program(&tree()).card().clone();
    let binding = Binding::new(99, raw.abilities[0].node.scope);
    let mut objects = zone(ZoneKind::Hand, 99);
    let Selector::Zone {
        binding: candidate,
        players: audience,
        predicate,
        ..
    } = &mut objects
    else {
        panic!("private hand query")
    };
    *candidate = binding;
    *audience = players(PlayerRelation::Opponents);
    **predicate = Expr::Compute(Box::new(Predicate::NamesIntersect {
        left: Expr::Live(Box::new(NamesRead::Names {
            object: ObjectView::Current {
                object: Box::new(ObjectOperand::Bound { binding }),
            },
        })),
        right: Expr::Literal(vec![CardName("private-card".into())]),
    }));
    let Effect::Continuous { condition, .. } = &mut raw.abilities[0].node.declarations[0] else {
        panic!("conditional Grant")
    };
    *condition = Some(Expr::Compute(Box::new(Predicate::Exists { objects })));
    let checked = WellFormedCardProgram::check(raw).unwrap();
    let mut game = Game::new(
        keyword_catalog(),
        &setup(1, json!([])),
        &Value::Null,
        &Value::Null,
        "private-static-grant",
    )
    .unwrap();
    game.load_internal_card("unit-follower", &checked)
        .unwrap_err();
}

#[test]
fn conditional_grants_keep_other_families_and_cross_zone_conditions_closed() {
    let mut mixed = tree();
    mixed["cards"]["unit-follower"]["abilities"][0]["static"]["effects"][1] =
        json!({"cost_mod":{"delta":-1}});
    lowerer().lower(&mixed).unwrap_err();
    // Each grant is admitted unconditionally, so only its condition can cause the rejection.
    for (zones, grant) in [
        (
            json!("equipment"),
            json!({"on":"host","keywords":["storm"]}),
        ),
        (json!(["field", "ex"]), json!({"keywords":["rush"]})),
    ] {
        let direct = json!({"static":{"zone":zones,"effects":[{"grant":grant}]}});
        lowerer()
            .lower(&equipment_played::tree(&direct, "unit-follower"))
            .unwrap();
        let conditional = json!({"static":{"zone":zones,"effects":[
            {"if":{"cond":{"awakened":true},"then":[{"grant":grant}]}}
        ]}});
        lowerer()
            .lower(&equipment_played::tree(&conditional, "unit-follower"))
            .unwrap_err();
    }
}

#[test]
fn granted_static_definitions_keep_per_grant_conditions_closed() {
    let nested = |effects: Value| {
        equipment_played::tree(
            &json!({"static":{"effects":[{"grant":{"abilities":[{"static":{"effects":effects}}]}}]}}),
            "unit-follower",
        )
    };
    let conditional =
        json!({"if":{"cond":{"awakened":true},"then":[{"grant":{"keywords":["bane"]}}]}});
    lowerer()
        .lower(&nested(json!([{"grant":{"keywords":["storm"]}}])))
        .unwrap();
    for effects in [
        json!([{"grant":{"keywords":["storm"]}}, conditional.clone()]),
        json!([conditional]),
    ] {
        lowerer().lower(&nested(effects)).unwrap_err();
    }
}
