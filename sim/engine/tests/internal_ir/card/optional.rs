use super::*;
use crate::payment_fixtures;
use sve_engine::game::internal::InputDomain;
use sve_engine::game::player::DecisionShape;

fn tree() -> Value {
    payment_fixtures::optional_document(fanfare::expanded::tree()).unwrap()
}

#[test]
fn optional_declaration_rejects_activation_and_exchange() {
    let mut activation = tree();
    let entry = &mut activation["cards"]["unit-follower"]["abilities"][0];
    let body = entry.as_object_mut().unwrap().remove("fanfare").unwrap();
    entry["activate"] = body;
    entry["activate"]["cost"] = json!({"pp":0});
    lowerer().lower(&activation).unwrap_err();
    let mut tree = tree();
    let mut exchange = tree["cards"]["unit-follower"]["abilities"][0].clone();
    exchange.as_object_mut().unwrap().remove("fanfare");
    exchange["play"] = json!({"optional_cost":{"to_cemetery":{"sel":{"who":"self","zone":"field","kind":"follower"},"n":1}},"optional_cost_delta":-1});
    tree["cards"]["unit-follower"]["abilities"]
        .as_array_mut()
        .unwrap()
        .push(exchange);
    lowerer().lower(&tree).unwrap_err();
}

#[test]
fn player_pipeline_illegal_optional_payment_reverts_without_reviving_the_pending_token() {
    use crate::player_pipeline::{answer, question as player_question};
    use sve_engine::game::player::{Command, QuestionShape, SubmissionKind, Viewer};

    let programs = lowerer().lower(&tree()).unwrap();
    let mut initial = setup(1, json!([]));
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"s","card":"unit-follower"}]);
    let mut game = Game::new(
        catalog(),
        &initial,
        &Value::Null,
        &Value::Null,
        "player-revert",
    )
    .unwrap();
    game.load_internal_card("unit-follower", &programs["unit-follower"])
        .unwrap();
    game.play_internal_card("s", PlayerId { seat: 1 }).unwrap();
    game.advance_player_input();
    let pending = player_question(&game, Viewer::P1);
    assert_eq!(
        answer(&mut game, Viewer::P1, Answer::Pending(1)).kind,
        SubmissionKind::Applied
    );
    assert_eq!(
        answer(&mut game, Viewer::P1, Answer::OptionalCost(true)).kind,
        SubmissionKind::Applied
    );
    let failed = answer(&mut game, Viewer::P1, Answer::Targets(vec![0]));
    assert_eq!(failed.kind, SubmissionKind::Reverted);
    let retry = player_question(&game, Viewer::P1);
    assert!(matches!(
        retry.shape,
        QuestionShape::Decision(DecisionShape::Pending(_))
    ));
    assert_ne!(retry.token, pending.token);
    let before = exact_authority(&game);
    let rejected = game.submit_player(
        Viewer::P1,
        Command::Answer {
            token: pending.token,
            answer: Answer::Pending(1),
        },
    );
    assert_eq!(rejected.kind, SubmissionKind::Rejected);
    assert_eq!(exact_authority(&game), before);
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(state["P1"]["pp"]["current"], 1);
    assert_eq!(state["objects"]["f"]["damage"], 0);
    assert_eq!(state["P1"]["field"], json!(["s"]));
}

#[test]
fn ordered_trigger_costs_require_enough_pp_for_all_steps_before_asking() {
    let mut tree = tree();
    tree["cards"]["unit-follower"]["abilities"][0]["fanfare"] = json!({
        "cost":{"steps":[{"pp":1},{"discard":{"sel":{"who":"self","zone":"hand"},"n":1}},{"pp":3}]},
        "do":[{"draw":{"n":1}}]
    });
    let programs = lowerer().lower(&tree).unwrap();
    for (accept, pp) in [(false, 5_i64), (true, 5), (true, 4)] {
        let mut initial = setup(1, json!([{"id":"d","card":"unit-spell"}]));
        initial["players"]["P1"]["zones"]["hand"] =
            json!([{"id":"s","card":"unit-follower"},{"id":"h","card":"unit-spell"}]);
        initial["players"]["P1"]["pp"] = json!({"current":pp,"max":pp});
        let mut game =
            Game::new(catalog(), &initial, &Value::Null, &Value::Null, "multi-pay").unwrap();
        game.load_internal_card("unit-follower", &programs["unit-follower"])
            .unwrap();
        game.load_internal_card("unit-spell", &card(vec![]))
            .unwrap();
        game.play_internal_card("s", PlayerId { seat: 1 }).unwrap();
        let pending = game.internal_pending_choice().unwrap().unwrap();
        let before = game.projection(View::Referee).unwrap();
        let declaration = game
            .answer_internal_card(pending.actor, pending.token, Answer::Pending(1))
            .unwrap();
        if pp == 4 {
            assert!(matches!(declaration, CardPlay::Cancelled));
            assert_payment_state(&game.projection(View::Referee).unwrap(), &before);
            continue;
        }
        let CardPlay::Awaiting(declare) = declaration else {
            panic!("declaration")
        };
        let play = game
            .answer_internal_card(declare.actor, declare.token, Answer::OptionalCost(accept))
            .unwrap();
        if !accept {
            assert!(matches!(play, CardPlay::Cancelled));
            assert_payment_state(&game.projection(View::Referee).unwrap(), &before);
            continue;
        }
        let CardPlay::Awaiting(material) = play else {
            panic!("hand materials")
        };
        assert!(game.internal_decision(View::P2).is_none());
        assert_payment_state(&game.projection(View::Referee).unwrap(), &before);
        resolved(
            game.answer_internal_card(
                material.actor,
                material.token,
                Answer::CostMaterials(vec![0]),
            )
            .unwrap(),
        );
        let view = game.projection(View::Referee).unwrap();
        assert_eq!(view["P1"]["pp"]["current"], 0);
        assert_eq!(view["P1"]["cemetery"], json!(["h"]));
        assert_eq!(view["P1"]["hand"], json!(["d"]));
    }
}

fn assert_payment_state(view: &Value, before: &Value) {
    for key in ["P1", "P2", "objects"] {
        assert_eq!(
            view[key], before[key],
            "failed or pending payment preserves resources and objects"
        );
    }
}

fn resolution_tree(body: Value) -> Value {
    let mut tree = tree();
    let entry = &mut tree["cards"]["unit-follower"]["abilities"][0];
    entry.as_object_mut().unwrap().remove("fanfare");
    entry["auto"] = body;
    tree
}

fn start_resolution_cost_trigger(tree: &Value) -> (Game, CardPlay) {
    let program = lowerer().lower(tree).unwrap();
    let mut initial = setup(1, json!([{"id":"d","card":"unit-spell"}]));
    initial["players"]["P1"]["zones"]["hand"] = json!([]);
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"s","card":"unit-follower"}]);
    initial["players"]["P2"]["zones"]["field"] = json!([]);
    let mut game = Game::new(
        catalog(),
        &initial,
        &Value::Null,
        &Value::Null,
        "resolution-cost",
    )
    .unwrap();
    game.load_internal_card("unit-follower", &program["unit-follower"])
        .unwrap();
    game.load_internal_card("unit-spell", &card(vec![]))
        .unwrap();
    game.internal_rule_action(&json!({"do":"end-phase"}))
        .unwrap();
    let q = game.internal_pending_choice().unwrap().unwrap();
    let play = game
        .answer_internal_card(q.actor, q.token, Answer::Pending(1))
        .unwrap();
    (game, play)
}

#[test]
fn resolution_source_payment_preserves_prior_effects_and_ability_play_on_failure() {
    for failure in ["none", "late", "gone"] {
        let costs = if failure == "late" {
            json!({"steps":[{"act_self":true},{"act_self":true},{"self_to_cemetery":true}]})
        } else {
            json!({"steps":[{"act_self":true},{"self_to_cemetery":true}]})
        };
        let mut tree = resolution_tree(json!({
            "on":{"phase":{"whose":"self","which":"end"}},
            "do":[{"life":{"who":"self","delta":1}},
                {"pay":{"cost":costs,"do":[{"draw":{"n":1}}]}}]
        }));
        if failure == "gone" {
            tree["cards"]["unit-follower"]["abilities"][0]["auto"]["do"]
                .as_array_mut()
                .unwrap()
                .insert(1, json!({"move":{"ref":"this","to":"cemetery"}}));
        }
        let (mut game, play) = start_resolution_cost_trigger(&tree);
        let result = if failure == "none" {
            let CardPlay::Awaiting(cost) = play else {
                panic!("resolution cost");
            };
            assert_eq!(cost.domain, InputDomain::OptionalCost);
            assert_eq!(
                game.projection(View::Referee).unwrap()["P1"]["leader"]["life"],
                21
            );
            resolved(
                game.answer_internal_card(cost.actor, cost.token, Answer::OptionalCost(true))
                    .unwrap(),
            )
        } else {
            resolved(play)
        };
        assert!(
            result
                .progress
                .facts
                .iter()
                .any(|fact| matches!(fact, Fact::AbilityPlayed { .. }))
        );
        let state = game.projection(View::Referee).unwrap();
        assert_eq!(state["P1"]["leader"]["life"], 21);
        if failure == "none" {
            assert_eq!(state["P1"]["cemetery"], json!(["s"]));
            assert_eq!(state["P1"]["hand"], json!(["d"]));
        } else {
            drop(
                tree["cards"]["unit-follower"]["abilities"][0]["auto"]["do"]
                    .as_array_mut()
                    .unwrap()
                    .pop(),
            );
            let (unpaid, play) = start_resolution_cost_trigger(&tree);
            resolved(play);
            assert_payment_state(&state, &unpaid.projection(View::Referee).unwrap());
        }
    }
}

#[test]
fn resolution_source_payment_rejects_nonfield_sources_and_auto_head_spelling() {
    for body in [
        json!({"zone":"ex","on":{"phase":{"whose":"self","which":"end"}},
            "do":[{"pay":{"cost":{"self_to_cemetery":true},"do":[]}}]}),
        json!({"on":{"phase":{"whose":"self","which":"end"}},
            "cost":{"self_to_cemetery":true},"do":[]}),
    ] {
        let program = lowerer().lower(&resolution_tree(body)).unwrap();
        let mut game = Game::new(
            catalog(),
            &setup(1, json!([])),
            &Value::Null,
            &Value::Null,
            "reject-source-cost",
        )
        .unwrap();
        let before = exact_authority(&game);
        game.load_internal_card("unit-follower", &program["unit-follower"])
            .unwrap_err();
        assert_eq!(before, exact_authority(&game));
    }
}

#[test]
fn policy_host_preserves_real_reverted_payment_without_counting_it_as_rejection() {
    use sve_engine::host::{HostLimits, HostOutcome, PolicyHost};
    let programs = lowerer().lower(&tree()).unwrap();
    let mut initial = setup(1, json!([]));
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"s","card":"unit-follower"}]);
    let mut game = Game::new(
        catalog(),
        &initial,
        &Value::Null,
        &Value::Null,
        "host-revert",
    )
    .unwrap();
    game.load_internal_card("unit-follower", &programs["unit-follower"])
        .unwrap();
    game.play_internal_card("s", PlayerId { seat: 1 }).unwrap();
    game.advance_player_input();
    let mut host = PolicyHost::new(HostLimits {
        max_submissions: 3,
        max_retries: 0,
    });
    let report = host.run(&mut game);
    assert_eq!(report.outcome, HostOutcome::StepLimit);
    assert_eq!(report.stats.submissions, 3);
    assert_eq!(report.stats.applied, 2);
    assert_eq!(report.stats.reverted, 1);
    assert_eq!(report.stats.cancelled, 0);
    assert_eq!(report.stats.rejected, 0);
}
