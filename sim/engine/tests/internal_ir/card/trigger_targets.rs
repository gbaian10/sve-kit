use super::*;
use sve_battle_contract::Seat;
use sve_battle_contract::event::{EventBody, PendingCancelReason};
use sve_battle_contract::observation::TriggerTiming;
use sve_engine::game::internal::{DamageShare, InputDomain, ResumeStage};
use sve_engine::game::player::Viewer;

fn tree(head: &str, body: Value) -> Value {
    let mut tree = fanfare::expanded::tree().clone();
    let mut entry = tree["cards"]["BP08-038"]["abilities"][0].clone();
    entry.as_object_mut().unwrap().remove("fanfare");
    entry[head] = body;
    tree["cards"]["BP08-038"]["abilities"] = json!([entry]);
    tree
}

#[test]
fn every_trigger_head_lowers_targets_and_payments() {
    let target =
        json!({"bind":"enemy","from":{"who":"opp","zone":"field","kind":"follower"},"n":1});
    for (head, subscription) in [
        ("fanfare", Value::Null),
        ("lastword", Value::Null),
        ("evolve_time", Value::Null),
        ("super_evolve_time", Value::Null),
        ("attack_time", Value::Null),
        ("auto", json!({"phase":{"whose":"self","which":"end"}})),
        ("auto", json!({"damaged":{"recipient":"this"}})),
        ("auto", json!({"left_field":{"ref":"this"}})),
        ("auto", json!({"enter_field":{"ref":"this"}})),
    ] {
        for mut body in [
            json!({"targets":[target],"do":[{"buff":{"on":"enemy","power":-1}}]}),
            json!({"cost":{"pp":1},"do":[{"life":{"who":"self","delta":1}}]}),
            json!({"cost":{"pp":1},"targets":[target],"do":[{"banish":"enemy"}]}),
            json!({"optional_cost":{"pp":1,"result":"paid"},"targets":[target],"do":[{"if":{"cond":{"paid":{"receipt":"paid"}},"then":[{"destroy":"enemy"}]}}]}),
            json!({"do":[{"choose":{"bind":"enemy","from":{"who":"opp","zone":"field","kind":"follower"},"n":1}},{"buff":{"on":"enemy","power":-1}}]}),
        ] {
            if !subscription.is_null() {
                body["on"] = subscription.clone();
            }
            lowerer().lower(&tree(head, body)).unwrap();
        }
    }
}

#[test]
fn formal_play_constructs_load_for_triggers_and_activations() {
    let target =
        json!({"bind":"enemy","from":{"who":"opp","zone":"field","kind":"follower"},"n":1});
    let mut modal_target = target.clone();
    modal_target["option"] = json!(1);
    for body in [
        json!({"targets":[modal_target],"do":[{"choice":{"n":1,"options":[[{"buff":{"on":"enemy","power":1}}],[{"draw":{"n":1}}]]}}]}),
        json!({"targets":[target],"do":[{"damage":{"to":"enemy","n":2,"distribute":true}}]}),
        json!({"targets":[target],"do":[{"buff":{"on":"enemy","power":{"at":"resolution","value":{"count":{"who":"self","zone":"cemetery"}}}}}]}),
    ] {
        let mut activated = body.clone();
        activated["cost"] = json!({"pp":1});
        for (head, body) in [
            ("activate", activated),
            ("attack_time", body.clone()),
            ("super_evolve_time", body.clone()),
            ("lastword", body),
        ] {
            let program = program(head, body);
            let mut game = Game::new(
                catalog(),
                &setup(1, json!([])),
                &Value::Null,
                &Value::Null,
                "formal-trigger",
            )
            .unwrap();
            game.load_internal_card("unit-follower", &program).unwrap();
        }
    }
}

#[test]
fn ordinary_fanfare_commits_only_after_its_target_is_chosen() {
    let mut expanded = tree(
        "fanfare",
        json!({
            "targets":[{"bind":"enemy","from":{"who":"opp","zone":"field","kind":"follower"},"n":1}],
            "do":[{"buff":{"on":"enemy","power":-1}}]
        }),
    );
    expanded["cards"] = json!({"unit-follower":expanded["cards"]["BP08-038"]});
    let typed = lowerer()
        .lower(&expanded)
        .unwrap()
        .remove("unit-follower")
        .unwrap();
    let mut initial = setup(1, json!([]));
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"s","card":"unit-follower"}]);
    initial["players"]["P1"]["zones"]["field"] = json!([]);
    initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"unit-follower"}]);
    let mut game = Game::new(
        catalog(),
        &initial,
        &Value::Null,
        &Value::Null,
        "ordinary-targets",
    )
    .unwrap();
    game.load_internal_card("unit-follower", &typed).unwrap();
    assert!(matches!(
        game.play_internal_card("s", PlayerId { seat: 1 }).unwrap(),
        CardPlay::Entered(_)
    ));
    let pending = game.internal_pending_choice().unwrap().unwrap();
    let CardPlay::Awaiting(targets) = game
        .answer_internal_card(pending.actor, pending.token, Answer::Pending(1))
        .unwrap()
    else {
        panic!("target declaration")
    };
    assert!(matches!(targets.domain, InputDomain::Targets(_)));
    assert_eq!(
        game.projection(View::Referee).unwrap()["objects"]["enemy"]["power"],
        2
    );
    let result = resolved(
        game.answer_internal_card(targets.actor, targets.token, Answer::Targets(vec![0]))
            .unwrap(),
    );
    assert_eq!(
        game.projection(View::Referee).unwrap()["objects"]["enemy"]["power"],
        1
    );
    assert_eq!(
        result
            .progress
            .facts
            .iter()
            .filter(|fact| matches!(fact, Fact::AbilityPlayed { .. }))
            .count(),
        1
    );
}

fn program(head: &str, body: Value) -> WellFormedCardProgram {
    let mut expanded = tree(head, body);
    expanded["cards"] = json!({"unit-follower":expanded["cards"]["BP08-038"]});
    lowerer()
        .lower(&expanded)
        .unwrap()
        .remove("unit-follower")
        .unwrap()
}

/// Both seats see the phase occurrence queue, then either its public targets before the
/// play or its cancellation with the reason the rules gave.
fn assert_occurrence_events(game: &Game, accept: bool, has_target: bool) {
    for viewer in [Viewer::P1, Viewer::P2] {
        let events = wire_event_values::bodies(game, viewer);
        let Some(pending) = events.iter().position(|event| {
            matches!(
                event,
                EventBody::TriggerPending {
                    controller: Seat::P1,
                    timing: Some(TriggerTiming::Phase),
                    ..
                }
            )
        }) else {
            panic!("the phase-triggered ability must enter the queue");
        };
        let targets = events.iter().position(|event| {
            matches!(event, EventBody::TargetsDeclared {
                player: Seat::P1, source: Some(_), targets,
            } if targets.len() == 1)
        });
        let cancelled = events.iter().enumerate().find_map(|(index, event)| {
            if let EventBody::PendingCancelled { reason, .. } = event {
                Some((index, *reason))
            } else {
                None
            }
        });
        if accept && has_target {
            let played = events
                .iter()
                .position(|event| matches!(event, EventBody::AbilityPlayed { .. }))
                .unwrap();
            assert!(
                targets.is_some_and(|declared| pending < declared && declared < played),
                "public targets are declared after queueing and before the play"
            );
            assert_eq!(cancelled, None, "a played occurrence is not cancelled");
        } else {
            assert_eq!(targets, None, "a cancelled occurrence declares no targets");
            let Some((index, reason)) = cancelled else {
                panic!("the occurrence must be cancelled");
            };
            assert!(pending < index, "only a queued occurrence can be cancelled");
            assert_eq!(
                reason,
                if has_target {
                    PendingCancelReason::UnpaidCost
                } else {
                    PendingCancelReason::Rule
                },
                "declining the head cost and lacking a target have different reasons"
            );
        }
    }
}

#[test]
fn phase_targets_precede_head_payment_and_failed_declarations_cancel() {
    let program = program(
        "auto",
        json!({
            "on":{"phase":{"whose":"self","which":"end"}},
            "cost":{"pp":1},
            "targets":[{"bind":"enemy","from":{"who":"opp","zone":"field","kind":"follower"},"n":1}],
            "do":[{"damage":{"to":"enemy","n":1}}]
        }),
    );
    for (accept, has_target) in [(true, true), (false, true), (true, false)] {
        let mut initial = setup(1, json!([]));
        initial["players"]["P1"]["pp"] = json!({"current":3,"max":3});
        initial["players"]["P1"]["zones"]["hand"] = json!([]);
        initial["players"]["P1"]["zones"]["field"] = json!([{"id":"s","card":"unit-follower"}]);
        if !has_target {
            initial["players"]["P2"]["zones"]["field"] = json!([]);
        }
        let mut game = Game::new(
            catalog(),
            &initial,
            &Value::Null,
            &Value::Null,
            "phase-targets",
        )
        .unwrap();
        game.load_internal_card("unit-follower", &program).unwrap();
        game.advance_player_input();
        game.internal_rule_action(&json!({"do":"end-phase"}))
            .unwrap();
        let pending = game.internal_pending_choice().unwrap().unwrap();
        let result = game
            .answer_internal_card(pending.actor, pending.token, Answer::Pending(1))
            .unwrap();
        let result = if has_target {
            let CardPlay::Awaiting(payment) = result else {
                panic!("head declaration")
            };
            assert_eq!(payment.domain, InputDomain::OptionalCost);
            game.answer_internal_card(payment.actor, payment.token, Answer::OptionalCost(accept))
                .unwrap()
        } else {
            result
        };
        if accept && has_target {
            let CardPlay::Awaiting(targets) = result else {
                panic!("targets before payment")
            };
            assert!(matches!(targets.domain, InputDomain::Targets(_)));
            assert_eq!(
                game.projection(View::Referee).unwrap()["P1"]["pp"]["current"],
                3
            );
            resolved(
                game.answer_internal_card(targets.actor, targets.token, Answer::Targets(vec![0]))
                    .unwrap(),
            );
        } else {
            assert!(matches!(result, CardPlay::Cancelled));
        }
        if has_target {
            assert_eq!(
                game.projection(View::Referee).unwrap()["objects"]["f"]["damage"],
                u8::from(accept)
            );
        }
        assert_eq!(
            game.projection(View::Referee).unwrap()["P1"]["pp"]["current"],
            3 - u8::from(accept && has_target)
        );
        game.advance_player_input();
        assert_occurrence_events(&game, accept, has_target);
    }
}

#[test]
fn damaged_targets_are_declared_by_the_controller_on_the_opponents_turn() {
    let program = program(
        "auto",
        json!({
            "on":{"damaged":{"recipient":"this"}},
            "targets":[{"bind":"enemy","from":{"who":"opp","zone":"field","kind":"follower"},"n":1}],
            "do":[{"buff":{"on":"enemy","power":-1}}]
        }),
    );
    let mut initial = setup(1, json!([]));
    initial["turn"]["active"] = json!("P2");
    initial["players"]["P1"]["zones"]["hand"] = json!([]);
    initial["players"]["P1"]["zones"]["field"] =
        json!([{"id":"s","card":"unit-follower","state":{"acted":true}}]);
    initial["players"]["P2"]["zones"]["field"] =
        json!([{"id":"f","card":"unit-follower","state":{"entered_this_turn":false}}]);
    let mut game = Game::new(
        catalog(),
        &initial,
        &Value::Null,
        &Value::Null,
        "opponent-damage",
    )
    .unwrap();
    game.load_internal_card("unit-follower", &program).unwrap();
    game.internal_rule_action(&json!({"do":"attack","attacker":"f","target":"s"}))
        .unwrap();
    quick::pass(&mut game);
    let pending = game.internal_pending_choice().unwrap().unwrap();
    assert_eq!(pending.actor, PlayerId { seat: 2 });
    let CardPlay::Awaiting(active_targets) = game
        .answer_internal_card(pending.actor, pending.token, Answer::Pending(1))
        .unwrap()
    else {
        panic!("active player targets")
    };
    resolved(
        game.answer_internal_card(
            active_targets.actor,
            active_targets.token,
            Answer::Targets(vec![0]),
        )
        .unwrap(),
    );
    game.resume_internal_card().unwrap();
    let pending = game.internal_pending_choice().unwrap().unwrap();
    let CardPlay::Awaiting(targets) = game
        .answer_internal_card(pending.actor, pending.token, Answer::Pending(1))
        .unwrap()
    else {
        panic!("opponent turn targets")
    };
    assert_eq!(targets.actor, PlayerId { seat: 1 });
    resolved(
        game.answer_internal_card(targets.actor, targets.token, Answer::Targets(vec![0]))
            .unwrap(),
    );
    assert_eq!(
        game.projection(View::Referee).unwrap()["objects"]["f"]["power"],
        1
    );
}

#[test]
fn ex_follower_phase_runs_only_on_its_controllers_turn_and_reads_its_counter() {
    for active in ["P1", "P2"] {
        let program = program(
            "auto",
            json!({"zone":"ex", "on":{"phase":{"whose":"self","which":"end"}},
                "do":[{"damage":{"to":{"leader":"opp"},
                    "n":{"counter":{"on":"this","name":"phase"}}}}]}),
        );
        let mut initial = setup(1, json!([]));
        initial["turn"]["active"] = json!(active);
        for player in ["P1", "P2"] {
            initial["players"][player]["zones"]["hand"] = json!([]);
            initial["players"][player]["zones"]["field"] = json!([]);
        }
        initial["players"]["P1"]["zones"]["ex"] = json!([
            {"id":"source","card":"unit-follower","state":{"counters":{"phase":3}}}
        ]);
        let mut game = Game::new(
            catalog(),
            &initial,
            &Value::Null,
            &Value::Null,
            "ex-follower-phase",
        )
        .unwrap();
        game.load_internal_card("unit-follower", &program).unwrap();
        assert_eq!(
            game.internal_rule_action(&json!({"do":"end-phase"}))
                .unwrap()
                .outcome,
            "resolved"
        );
        let pending = game.internal_pending_choice().unwrap();
        if active == "P1" {
            let question = pending.unwrap();
            assert_eq!(question.actor, PlayerId { seat: 1 });
            let InputDomain::Pending(options) = &question.domain else {
                panic!("phase trigger")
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
            if game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
                game.resume_internal_card().unwrap();
            }
        } else {
            assert!(
                pending.is_none(),
                "an opponent end phase does not trigger the own-phase ability"
            );
        }
        let view = game.projection(View::Referee).unwrap();
        assert_eq!(
            view["P2"]["leader"]["life"],
            if active == "P1" { 17 } else { 20 }
        );
        assert_eq!(view["P1"]["ex"], json!(["source"]));
        assert_eq!(view["objects"]["source"]["generation"], 0);
        assert_eq!(view["objects"]["source"]["counters"]["phase"], 3);
    }
}

#[test]
fn ex_follower_non_phase_entry_is_rejected_at_lowering() {
    let mut body = json!({"zone":"field", "on":{"enter_field":{"ref":"this"}}, "do":[]});
    lowerer().lower(&tree("auto", body.clone())).unwrap();
    body["zone"] = json!("ex");
    let error = lowerer().lower(&tree("auto", body)).unwrap_err();
    assert_eq!(
        error.code, "unsupported_construct",
        "the valid entry observer cannot acquire an EX observation scope"
    );
    assert_eq!(error.path, "/cards/BP08-038/abilities/0");
}

#[test]
fn fanfare_distributes_damage_after_declaring_its_targets() {
    let program = program(
        "fanfare",
        json!({
            "targets":[{"bind":"enemy","from":{"who":"opp","zone":"field","kind":"follower"},"n":2}],
            "do":[{"damage":{"to":"enemy","n":3,"distribute":true}}]
        }),
    );
    let mut initial = setup(1, json!([]));
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"s","card":"unit-follower"}]);
    initial["players"]["P2"]["zones"]["field"] =
        json!([{"id":"a","card":"unit-follower"},{"id":"b","card":"unit-follower"}]);
    let mut game = Game::new(
        catalog(),
        &initial,
        &Value::Null,
        &Value::Null,
        "trigger-distribution",
    )
    .unwrap();
    game.load_internal_card("unit-follower", &program).unwrap();
    assert!(matches!(
        game.play_internal_card("s", PlayerId { seat: 1 }).unwrap(),
        CardPlay::Entered(_)
    ));
    let pending = game.internal_pending_choice().unwrap().unwrap();
    let CardPlay::Awaiting(targets) = game
        .answer_internal_card(pending.actor, pending.token, Answer::Pending(1))
        .unwrap()
    else {
        panic!("targets")
    };
    let CardPlay::Awaiting(distribution) = game
        .answer_internal_card(targets.actor, targets.token, Answer::Targets(vec![0, 1]))
        .unwrap()
    else {
        panic!("distribution")
    };
    assert!(matches!(distribution.domain, InputDomain::Distribution(_)));
    resolved(
        game.answer_internal_card(
            distribution.actor,
            distribution.token,
            Answer::Distribution(vec![
                DamageShare {
                    handle: 0,
                    amount: Nat(1),
                },
                DamageShare {
                    handle: 1,
                    amount: Nat(2),
                },
            ]),
        )
        .unwrap(),
    );
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(state["objects"]["a"]["damage"], 1);
    assert_eq!(state["objects"]["b"]["damage"], 2);
}

#[test]
fn attack_target_condition_can_share_a_capability_with_its_prevention_body() {
    let program = program(
        "attack_time",
        json!({"do":[{"if":{
            "cond":{"is":{"ref":"attack_target","kind":"follower"}},
            "then":[{"apply":{"on":"this","until":"turn","effect":{"prevent":{"kind":"any"}}}}]
        }}]}),
    );
    let mut abilities = program.card().abilities.clone();
    abilities.push(ability(
        1000,
        vec![damage(
            1001,
            RecipientSet::Objects {
                objects: Selector::Objects {
                    objects: vec![ObjectOperand::SourceHolder {}],
                },
            },
            1,
        )],
    ));
    let program = card(abilities);
    for target in ["f", "P2.leader"] {
        let mut initial = setup(1, json!([]));
        initial["players"]["P1"]["zones"]["hand"] = json!([]);
        initial["players"]["P1"]["zones"]["field"] = json!([
            {"id":"s","card":"unit-follower","state":{"entered_this_turn":false}}
        ]);
        initial["players"]["P2"]["zones"]["field"][0]["state"] = json!({"acted":true});
        let mut game = Game::new(
            catalog(),
            &initial,
            &Value::Null,
            &Value::Null,
            "shared-capability",
        )
        .unwrap();
        game.load_internal_card("unit-follower", &program).unwrap();
        game.load_internal_card("unit-spell", &card(vec![]))
            .unwrap();
        game.internal_rule_action(&json!({"do":"attack","attacker":"s","target":target}))
            .unwrap();
        finish_attack(&mut game);
        let state = game.projection(View::Referee).unwrap();
        assert_eq!(state["objects"]["s"]["damage"], 0_u8);
        if target == "f" {
            assert_eq!(state["objects"]["f"]["damage"], 2_u8);
        } else {
            assert_eq!(state["P2"]["leader"]["life"], 18_u8);
            assert_eq!(state["objects"]["f"]["damage"], 0_u8);
        }
        game.activate_internal_card("s", AbilityId(1000), PlayerId { seat: 1 })
            .unwrap();
        finish_attack(&mut game);
        assert_eq!(
            game.projection(View::Referee).unwrap()["objects"]["s"]["damage"],
            u8::from(target != "f")
        );
    }
}

#[expect(
    clippy::panic,
    reason = "Unexpected decisions invalidate the synthetic attack scenario."
)]
fn finish_attack(game: &mut Game) {
    for _ in 0_u8..20_u8 {
        if game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
            game.resume_internal_card().unwrap();
        } else if let Some(question) = game.internal_pending_choice().unwrap() {
            let InputDomain::Pending(options) = &question.domain else {
                panic!("attack occurrence")
            };
            game.answer_internal_card(
                question.actor,
                question.token,
                Answer::Pending(options[0].handle),
            )
            .unwrap();
        } else if let Some(question) = game.internal_quick_choice().unwrap() {
            game.answer_internal_card(question.actor, question.token, Answer::Quick(None))
                .unwrap();
        } else {
            return;
        }
    }
    panic!("attack did not finish")
}

#[test]
fn an_admitted_capability_location_does_not_authorize_an_unrelated_predicate() {
    let valid = program(
        "attack_time",
        json!({"do":[{"if":{
            "cond":{"is":{"ref":"attack_target","kind":"follower"}},
            "then":[{"apply":{"on":"this","until":"turn","effect":{"prevent":{"kind":"any"}}}}]
        }}]}),
    );
    let mut raw = valid.card().clone();
    let steps = &mut raw.abilities[0].node.body.as_mut().unwrap().steps;
    let mut extra = steps[0].clone();
    let Node::Control {
        control:
            Control::If {
                condition,
                then_body,
                ..
            },
    } = &mut extra.node
    else {
        panic!("attack condition")
    };
    let Expr::Compute(expression) = condition else {
        panic!("attack predicate")
    };
    let Predicate::Exists {
        objects: Selector::Filter { predicate, .. },
    } = expression.as_ref()
    else {
        panic!("attack target")
    };
    let Expr::Compute(predicate) = predicate.as_ref() else {
        panic!("target predicate")
    };
    let Predicate::RecipientIsFollower { recipient, .. } = predicate.as_ref() else {
        panic!("target recipient")
    };
    *condition = Expr::Compute(Box::new(Predicate::RecipientIsFollower {
        recipient: recipient.clone(),
        objects: Selector::Objects {
            objects: vec![ObjectOperand::SourceHolder {}],
        },
    }));
    then_body.steps.clear();
    then_body.scope = ScopeId(1000);
    steps.push(extra);
    let invalid = WellFormedCardProgram::check(raw).unwrap();
    let mut game = Game::new(
        catalog(),
        &setup(1, json!([])),
        &Value::Null,
        &Value::Null,
        "mixed-capability-location",
    )
    .unwrap();
    let mut admitted = Game::new(
        catalog(),
        &setup(1, json!([])),
        &Value::Null,
        &Value::Null,
        "valid-capability-location",
    )
    .unwrap();
    admitted
        .load_internal_card("unit-follower", &valid)
        .unwrap();
    let before = exact_authority(&game);
    let rejected = game.load_internal_card("unit-follower", &invalid);
    assert!(
        matches!(rejected, Err(sve_engine::EngineFailure::Unsupported(_))),
        "{rejected:?}"
    );
    assert_eq!(exact_authority(&game), before);
}
