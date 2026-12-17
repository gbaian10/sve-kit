use super::*;
use alloc::collections::BTreeMap;
use sve_engine::game::internal::InputDomain;

fn tree() -> Value {
    evolution_linked_movement::tree(&[(
        "activate",
        json!({
            "cost":{"act_self":true},
            "targets":[
                {"bind":"ally","option":1,"from":{"who":"self","zone":"field","kind":"follower","other":true},"n":1},
                {"bind":"enemy","option":2,"from":{"who":"opp","zone":"field","kind":"follower"},"n":1}
            ],
            "do":[{"if":{"cond":{"combo":3},"then":[{"choice":{"n":1,"options":[
                [{"buff":{"on":"ally","power":2,"hp":2}}],
                [{"buff":{"on":"enemy","power":-2,"hp":-2}}]
            ]}}]}}]
        }),
    )])
}

#[test]
fn conditioned_choice_quick_quote_skips_inactive_mode_targets_and_checks_active_ones() {
    let mut tree = tree();
    let mut body = tree["cards"]["unit-follower"]["abilities"][0]["activate"].take();
    body.as_object_mut().unwrap().remove("cost");
    body["targets"].as_array_mut().unwrap().remove(0);
    body["targets"][0]["option"] = json!(1);
    body["do"][0]["if"]["then"][0]["choice"]["options"] = json!([
        [{"damage":{"to":"enemy","n":1}}]
    ]);
    let mut source = tree["cards"]["unit-follower"].take();
    source["abilities"][0]
        .as_object_mut()
        .unwrap()
        .remove("activate");
    source["abilities"][0]["spell"] = body;
    tree["cards"] = json!({"unit-spell":source});
    let mut lowered = lowerer()
        .lower_with_printed_costs(&tree, &BTreeMap::from([("unit-spell".into(), Nat(1))]))
        .unwrap();
    let spell = lowered.remove("unit-spell").unwrap().card().abilities[0].clone();
    let program = card(vec![spell, quick::permit()]);
    for (combo, enemy, offered) in [
        (0_u8, false, true),
        (2, false, false),
        (2, true, true),
        (3, false, false),
        (3, true, true),
    ] {
        let mut initial = setup(1, json!([]));
        initial["turn"]["active"] = json!("P2");
        initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"spell","card":"unit-spell"}]);
        initial["players"]["P1"]["zones"]["field"] = json!([]);
        initial["players"]["P2"]["zones"]["field"] = if enemy {
            json!([{"id":"enemy","card":"unit-follower"}])
        } else {
            json!([])
        };
        initial["semantic_state"]["counters_this_turn"]["P1"]["cards_played"] = json!(combo);
        let mut game = Game::new(
            catalog(),
            &initial,
            &Value::Null,
            &Value::Null,
            "conditional-quick",
        )
        .unwrap();
        game.load_internal_card("unit-spell", &program).unwrap();
        game.load_internal_card("unit-follower", &card(vec![]))
            .unwrap();
        game.internal_rule_action(&json!({"do":"end-phase"}))
            .unwrap();
        while game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
            game.resume_internal_card().unwrap();
        }
        let question = game.internal_quick_choice().unwrap().unwrap();
        let InputDomain::Quick { options, .. } = &question.domain else {
            panic!("Quick options");
        };
        assert_eq!(options.len(), usize::from(offered));
    }
}
