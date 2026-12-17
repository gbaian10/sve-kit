use super::*;
use sve_engine::EngineFailure;
use sve_engine::game::internal::{Answer, InputDomain};

fn after_move(counter_on: &Value, destination: &str) -> Value {
    let mut tree = fanfare::expanded::tree().clone();
    let mut seed = tree["cards"]["BP01-041"].clone();
    seed["abilities"][0]["activate"] = json!({
        "cost":{"pp":0},
        "targets":[{"bind":"chosen","from":{"who":"self","zone":"cemetery"},"n":1}],
        "do":[{"move":{"ref":"chosen","to":destination,"result":"moved"}},
            {"counter":{"on":counter_on,"name":"test","delta":1}}]
    });
    tree["cards"] = json!({"unit-follower":seed});
    tree
}

#[test]
fn implicit_old_selection_cannot_follow_a_new_generation_and_rolls_back_the_move() {
    let programs = lowerer()
        .lower(&after_move(&json!("chosen"), "ex"))
        .unwrap();
    let mut initial = setup(1, json!([]));
    initial["players"]["P1"]["zones"]["hand"] = json!([]);
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"s","card":"unit-follower"}]);
    initial["players"]["P1"]["zones"]["cemetery"] = json!([{"id":"material","card":"unit-amulet"}]);
    let mut game = Game::new(
        catalog(),
        &initial,
        &Value::Null,
        &Value::Null,
        "old-counter-binding",
    )
    .unwrap();
    game.load_internal_card("unit-follower", &programs["unit-follower"])
        .unwrap();
    game.load_internal_card("unit-amulet", &card(vec![]))
        .unwrap();
    let origin = game.clone();
    let CardPlay::Awaiting(question) = game
        .activate_internal_card("s", AbilityId(1), PlayerId { seat: 1 })
        .unwrap()
    else {
        panic!("target")
    };
    game.answer_internal_card(question.actor, question.token, Answer::Targets(vec![0]))
        .unwrap_err();
    transactions::assert_restored(&game, &origin);
}

#[test]
fn counter_follow_requires_an_explicit_successful_ex_movement_producer() {
    lowerer()
        .lower(&after_move(&json!({"follow":"missing"}), "ex"))
        .unwrap_err();
    lowerer()
        .lower(&after_move(&json!({"follow":"moved"}), "hand"))
        .unwrap_err();
    lowerer()
        .lower(&after_move(&json!({"follow":"moved"}), "ex"))
        .unwrap();
}

fn union_target(zones: &Value) -> Value {
    let mut tree = fanfare::expanded::tree().clone();
    let mut seed = tree["cards"]["BP01-041"].clone();
    seed["abilities"][0]["activate"] = json!({
        "cost":{"pp":0},
        "targets":[{"bind":"chosen","from":{"who":"self","zone":zones,"kind":"follower"},"n":1}],
        "do":[{"counter":{"on":"chosen","name":"test","delta":1}}]
    });
    tree["cards"] = json!({"unit-follower":seed});
    tree
}

#[test]
fn formal_counter_target_union_does_not_admit_hidden_or_duplicate_zones() {
    for zones in [
        json!(["field", "hand"]),
        json!(["field", "field"]),
        json!(["field", "cemetery"]),
    ] {
        lowerer().lower(&union_target(&zones)).unwrap_err();
    }
}

#[test]
fn counter_target_union_does_not_acquire_a_field_only_extremum_authority() {
    let mut tree = union_target(&json!("field"));
    tree["cards"]["unit-follower"]["abilities"][0]["activate"]["targets"][0]["from"]["where"] = json!({
        "cmp": {"left":{"power_of":"item"},"op":"eq", "right":{"agg":{
            "of":{"who":"self","zone":"field","kind":"follower"},
            "attr":"power","fn":"max"
        }}}
    });
    lowerer().lower(&tree).unwrap();
    tree["cards"]["unit-follower"]["abilities"][0]["activate"]["targets"][0]["from"]["zone"] =
        json!(["field", "ex"]);
    assert_eq!(
        lowerer().lower(&tree).unwrap_err().code,
        "unsupported_construct",
        "a mixed public pool cannot borrow the Field-only extremum guard"
    );
}

#[test]
fn ex_phase_source_carries_counters_to_field_and_rejects_invalid_counters() {
    let mut tree = fanfare::expanded::tree().clone();
    let mut entry = tree["cards"]["BP08-038"]["abilities"][0].clone();
    entry.as_object_mut().unwrap().remove("fanfare");
    entry["auto"] = json!({"on":{"phase":{"which":"end","whose":"self"}},"zone":"ex",
        "do":[{"move":{"ref":"this","to":"field"}}]});
    let meta = tree["cards"]["BP08-038"]["meta"].clone();
    tree["cards"] = json!({"unit-follower":{"meta":meta,"abilities":[entry]}});
    for zone in ["field", "hand"] {
        let mut invalid = tree.clone();
        invalid["cards"]["unit-follower"]["abilities"][0]["auto"]["zone"] = json!(zone);
        lowerer().lower(&invalid).unwrap_err();
    }
    let program = lowerer()
        .lower(&tree)
        .unwrap()
        .remove("unit-follower")
        .unwrap();
    for count in [0_i64, 1, -1] {
        let mut initial = setup(1, json!([]));
        initial["players"]["P1"]["zones"]["hand"] = json!([]);
        initial["players"]["P1"]["zones"]["field"] = json!([]);
        initial["players"]["P1"]["zones"]["ex"] =
            json!([{"id":"s","card":"unit-follower","state":{"counters":{"test":count}}}]);
        initial["players"]["P2"]["zones"]["field"] = json!([]);
        let mut game = Game::new(
            catalog(),
            &initial,
            &Value::Null,
            &Value::Null,
            "ex-source-entry",
        )
        .unwrap();
        game.load_internal_card("unit-follower", &program).unwrap();
        let origin = game.clone();
        let phase = game.internal_rule_action(&json!({"do":"end-phase"}));
        if count < 0 {
            assert!(
                matches!(phase, Err(EngineFailure::Invalid(message)) if message.contains("invalid card counter")),
                "the phase trigger cannot capture a source with invalid counters"
            );
            transactions::assert_restored(&game, &origin);
            continue;
        }
        assert_eq!(phase.unwrap().outcome, "resolved");
        let question = game.internal_pending_choice().unwrap().unwrap();
        let InputDomain::Pending(options) = &question.domain else {
            panic!("EX phase")
        };
        assert_eq!(options.len(), 1);
        resolved(
            game.answer_internal_card(
                question.actor,
                question.token,
                Answer::Pending(options[0].handle),
            )
            .unwrap(),
        );
        let view = game.projection(View::Referee).unwrap();
        assert_eq!(view["P1"]["field"], json!(["s"]));
        assert_eq!(view["P1"]["ex"], json!([]));
        assert_eq!(view["objects"]["s"]["generation"], 1_u8);
        assert_eq!(view["objects"]["s"]["counters"]["test"], count);
    }
}
