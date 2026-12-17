use super::*;
use sve_engine::game::internal::{DamageShare, InputDomain};

fn body() -> Value {
    json!({
        "targets":[{"bind":"enemy","option":1,"from":{"who":"opp","zone":"field","kind":"follower"},"n":1}],
        "do":[{"if":{"cond":{"awakened":true},"then":[{"choice":{"n":1,"options":[
            [{"damage":{"to":"enemy","n":1}}],
            [{"damage":{"to":{"who":"opp","zone":"field","kind":"follower"},"n":2}}]
        ]}}]}}]
    })
}

fn tree(head: &str, body: Value) -> Value {
    let mut tree = fanfare::expanded::tree().clone();
    let mut entry = tree["cards"]["BP08-038"]["abilities"][0].clone();
    entry.as_object_mut().unwrap().remove("fanfare");
    entry[head] = body;
    let meta = tree["cards"]["BP08-038"]["meta"].clone();
    tree["cards"] = json!({"unit-follower":{"meta":meta,"abilities":[entry]}});
    tree
}

#[test]
fn trigger_choice_rejects_extra_steps() {
    lowerer().lower(&tree("evolve_time", body())).unwrap();
    let mut direct = body();
    direct["do"] = direct["do"][0]["if"]["then"].clone();
    direct.as_object_mut().unwrap().remove("targets");
    direct["do"][0]["choice"]["options"][0] = json!([{"life":{"who":"self","delta":1}}]);
    for head in ["lastword", "attack_time", "super_evolve_time"] {
        lowerer().lower(&tree(head, direct.clone())).unwrap();
    }
    direct["do"]
        .as_array_mut()
        .unwrap()
        .push(json!({"draw":{"n":1_u64}}));
    lowerer().lower(&tree("evolve_time", direct)).err().unwrap();
}

#[test]
fn raw_modes_cannot_bypass_the_play_time_condition_contract() {
    let typed = lowerer()
        .lower(&tree("fanfare", body()))
        .unwrap()
        .remove("unit-follower")
        .unwrap();
    let mut candidate = typed.card().clone();
    let Node::Control {
        control: Control::If { condition, .. },
    } = &mut candidate.abilities[0].node.body.as_mut().unwrap().steps[0].node
    else {
        panic!("guarded mode")
    };
    *condition = Expr::Literal(Bool(true));
    WellFormedCardProgram::check(candidate).err().unwrap();
}

#[test]
fn phase_choice_checks_the_public_guard_when_the_occurrence_is_played() {
    let mut body = body();
    body["on"] = json!({"phase":{"whose":"self","which":"end"}});
    let typed = lowerer()
        .lower(&tree("auto", body))
        .unwrap()
        .remove("unit-follower")
        .unwrap();
    for maximum in [6_u8, 7] {
        let mut initial = setup(1, json!([]));
        initial["players"]["P1"]["pp"] = json!({"current":maximum,"max":maximum});
        initial["players"]["P1"]["zones"]["hand"] = json!([]);
        initial["players"]["P1"]["zones"]["field"] = json!([{"id":"s","card":"unit-follower"}]);
        let mut game = Game::new(
            catalog(),
            &initial,
            &Value::Null,
            &Value::Null,
            "phase-modes",
        )
        .unwrap();
        game.load_internal_card("unit-follower", &typed).unwrap();
        game.internal_rule_action(&json!({"do":"end-phase"}))
            .unwrap();
        let pending = game.internal_pending_choice().unwrap().unwrap();
        let result = game
            .answer_internal_card(pending.actor, pending.token, Answer::Pending(1))
            .unwrap();
        if maximum == 7 {
            let CardPlay::Awaiting(mode) = result else {
                panic!("active mode")
            };
            assert!(matches!(mode.domain, InputDomain::Modes { .. }));
            resolved(
                game.answer_internal_card(mode.actor, mode.token, Answer::Modes(vec![ModeId(2)]))
                    .unwrap(),
            );
        } else {
            resolved(result);
        }
        assert_eq!(
            game.projection(View::Referee).unwrap()["objects"]["f"]["damage"],
            if maximum == 7 { 2_u8 } else { 0 }
        );
    }
}

fn dynamic_choice(cap: &Value) -> Value {
    json!({"do":[{"choice":{"upto":cap,"options":[[{"life":{"who":"self","delta":1}}],[{"draw":{"n":1}}]]}}]})
}
#[test]
fn dynamic_mode_caps_reject_other_zones_players_filters_and_arithmetic() {
    for count in [
        json!({"who":"opp","zone":"field","trait":"absent"}),
        json!({"who":"self","zone":"hand","trait":"absent"}),
        json!({"who":"self","zone":"deck","trait":"absent"}),
        json!({"who":"self","zone":"cemetery","trait":"absent"}),
        json!({"who":"self","zone":"field"}),
        json!({"who":"self","zone":"field","trait":"absent","kind":"follower"}),
    ] {
        lowerer()
            .lower(&tree("fanfare", dynamic_choice(&json!({"count":count}))))
            .unwrap_err();
    }
    lowerer()
        .lower(&tree(
            "fanfare",
            dynamic_choice(
                &json!({"plus":[1,{"count":{"who":"self","zone":"field","trait":"absent"}}]}),
            ),
        ))
        .unwrap_err();
    let mut exact =
        dynamic_choice(&json!({"count":{"who":"self","zone":"field","trait":"absent"}}));
    exact["do"][0]["choice"]["n"] = exact["do"][0]["choice"]["upto"].take();
    exact["do"][0]["choice"]
        .as_object_mut()
        .unwrap()
        .remove("upto");
    lowerer().lower(&tree("fanfare", exact)).unwrap_err();
}
#[test]
fn hand_written_ir_cannot_turn_a_public_mode_count_into_a_hidden_hand_count() {
    let programs = lowerer()
        .lower(&tree(
            "fanfare",
            dynamic_choice(&json!({"count":{"who":"self","zone":"field","trait":"absent"}})),
        ))
        .unwrap();
    let mut bad = programs["unit-follower"].card().clone();
    let Node::Control {
        control: Control::Mode {
            count: Expr::Live(read),
            ..
        },
    } = &mut bad.abilities[0].node.body.as_mut().unwrap().steps[0].node
    else {
        panic!("direct live public count");
    };
    let NatRead::ZoneCount {
        selector: Selector::Zone { zone, .. },
    } = read.as_mut()
    else {
        panic!("a public field selector");
    };
    *zone = ZoneKind::Hand;
    assert!(
        WellFormedCardProgram::check(bad).is_err(),
        "the checker keeps hidden mode-count reads closed even when the lowerer is bypassed"
    );
}

fn mode_allocation_position() -> Value {
    let mut initial = setup(1, json!([]));
    initial["players"]["P1"]["zones"]["hand"] = json!([]);
    initial["players"]["P1"]["zones"]["field"] = json!([
        {"id":"s","card":"unit-follower"},{"id":"soil","card":"unit-amulet","state":{"counters":{"test":2_u8}}}
    ]);
    initial["players"]["P2"]["zones"]["field"] = json!([
        {"id":"one","card":"unit-follower","state":{"hp":10_u8,"max_hp":10_u8}},
        {"id":"two","card":"unit-follower","state":{"hp":10_u8,"max_hp":10_u8}}
    ]);
    initial
}

#[test]
fn mode_bodies_reject_nested_choices_even_inside_payment() {
    let nested = json!({"choice":{"n":1,"options":[
        [{"life":{"who":"self","delta":1}}],
        [{"life":{"who":"self","delta":2}}]
    ]}});
    for step in [
        nested.clone(),
        json!({"pay":{"cost":{"pp":1},"do":[nested]}}),
    ] {
        let document = equipment_played::tree(
            &json!({"activate":{"cost":{"pp":0},"do":[
                {"choice":{"n":1,"options":[[step],[{"life":{"who":"self","delta":3}}]]}}
            ]}}),
            "unit-follower",
        );
        let error = lowerer().lower(&document).unwrap_err();
        assert_eq!(error.code, "unsupported_construct");
        assert!(error.path.contains("/choice/options/0"), "{error:?}");
    }
}

#[test]
fn top_level_distribution_uses_its_own_group_with_multiple_targets() {
    let document = equipment_played::tree(
        &json!({"activate":{"cost":{"pp":0},"targets":[
            {"bind":"damaged","from":{"who":"opp","zone":"field","kind":"follower"},"n":2},
            {"bind":"unrelated","from":{"who":"self","zone":"field","kind":"follower"},"n":1}
        ],"do":[
            {"damage":{"to":"damaged","n":4,"distribute":true}},
            {"act":"unrelated"}
        ]}}),
        "unit-follower",
    );
    let program = lowerer()
        .lower(&document)
        .unwrap()
        .remove("unit-follower")
        .unwrap();
    let mut game = Game::new(
        catalog(),
        &mode_allocation_position(),
        &Value::Null,
        &Value::Null,
        "multiple-target-distribution",
    )
    .unwrap();
    game.load_internal_card("unit-follower", &program).unwrap();
    game.load_internal_card("unit-amulet", &card(vec![]))
        .unwrap();
    let CardPlay::Awaiting(first) = game
        .activate_internal_card(
            "s",
            program.card().abilities[0].node.id,
            PlayerId { seat: 1 },
        )
        .unwrap()
    else {
        panic!("first target group");
    };
    let InputDomain::Targets(domain) = &first.domain else {
        panic!("opposing targets");
    };
    assert_eq!(domain.members.len(), 2);
    let selected = domain.members.iter().map(|member| member.handle).collect();
    let CardPlay::Awaiting(second) = game
        .answer_internal_card(first.actor, first.token, Answer::Targets(selected))
        .unwrap()
    else {
        panic!("second target group");
    };
    let InputDomain::Targets(domain) = &second.domain else {
        panic!("unrelated allied target");
    };
    assert_eq!(domain.members.len(), 1);
    let CardPlay::Awaiting(distribution) = game
        .answer_internal_card(
            second.actor,
            second.token,
            Answer::Targets(vec![domain.members[0].handle]),
        )
        .unwrap()
    else {
        panic!("distribution after both target groups");
    };
    let InputDomain::Distribution(domain) = &distribution.domain else {
        panic!("only the damaged group is distributed");
    };
    assert_eq!(domain.members.len(), 2);
    let shares = domain
        .members
        .iter()
        .map(|member| DamageShare {
            handle: member.handle,
            amount: Nat(2),
        })
        .collect();
    resolved(
        game.answer_internal_card(
            distribution.actor,
            distribution.token,
            Answer::Distribution(shares),
        )
        .unwrap(),
    );
    let state = game.projection(View::Referee).unwrap();
    for id in ["one", "two"] {
        assert_eq!(state["objects"][id]["damage"], 2_u8);
    }
    assert_eq!(state["objects"]["s"]["acted"], true);
    assert_eq!(state["objects"]["s"]["damage"], 0_u8);
    assert_eq!(state["objects"]["soil"]["counters"]["test"], 2_u8);
}
