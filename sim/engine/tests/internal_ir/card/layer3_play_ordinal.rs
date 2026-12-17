use super::*;

fn ordinal_tree() -> Value {
    let mut tree = equipment_played::tree(
        &json!({"auto":{
            "on":{"played":{"who":"self","sel":{"kind":"spell","where":{"cmp":{
                "left":{"history_count":{"window":"this_turn","event":"played","who":"self","sel":{"kind":"spell"}}},
                "op":"eq","right":3
            }}}}},
            "do":[{"life":{"who":"self","delta":1}}]
        }}),
        "unit-amulet",
    );
    tree["cards"]["unit-amulet"]["abilities"][0]["line"] = json!(1);
    tree
}

#[test]
fn ordinal_conditions_keep_zero_other_players_and_other_history_events_closed() {
    let valid = ordinal_tree();
    let base = "/cards/unit-amulet/abilities/0/auto/on/played/sel/where/cmp";
    for (suffix, value) in [
        ("/right", json!(0)),
        ("/left/history_count/who", json!("opp")),
        ("/left/history_count/event", json!("evolved")),
        ("/op", json!("ge")),
    ] {
        let mut candidate = valid.clone();
        *candidate.pointer_mut(&format!("{base}{suffix}")).unwrap() = value;
        lowerer().lower(&candidate).unwrap_err();
    }
    let programs = lowerer().lower(&valid).unwrap();
    let mut raw = programs["unit-amulet"].card().clone();
    let TriggerCondition::Event {
        pattern: EventPattern::Play { predicate, .. },
    } = &mut raw.abilities[0].node.trigger.as_mut().unwrap().on
    else {
        panic!("play trigger");
    };
    let Expr::Compute(outer) = predicate else {
        panic!("guard");
    };
    let Predicate::And { predicates } = outer.as_mut() else {
        panic!("guard conjunction");
    };
    let Expr::Compute(guard) = &mut predicates[1] else {
        panic!("history guard");
    };
    let Predicate::CompareNat { right, .. } = guard.as_mut() else {
        panic!("ordinal");
    };
    *right = Expr::Literal(Nat(0));
    let rejected = WellFormedCardProgram::check(raw).map_or(true, |program| {
        game(1, 0)
            .load_internal_card("unit-amulet", &program)
            .is_err()
    });
    assert!(rejected);
}
