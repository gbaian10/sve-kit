use super::*;
use sve_engine::game::internal::{DecisionView, InputDomain};

fn tree(choice: &Value, action: &Value) -> Value {
    let mut tree = fanfare::expanded::tree().clone();
    let mut entry = tree["cards"]["BP08-038"]["abilities"][0].clone();
    entry.as_object_mut().unwrap().remove("fanfare");
    entry["activate"] = json!({"cost":{"pp":1},"do":[{"choose":choice},action]});
    let meta = tree["cards"]["BP08-038"]["meta"].clone();
    tree["cards"] = json!({"unit-follower":{"meta":meta,"abilities":[entry]}});
    tree
}

fn awaiting(play: CardPlay) -> DecisionView {
    let CardPlay::Awaiting(question) = play else {
        panic!("resolution choice")
    };
    question
}

#[test]
fn resolution_amulet_choice_reuses_public_handles_and_destroy() {
    let programs = lowerer()
        .lower(&tree(
            &json!({"bind":"t","from":{"who":"opp","zone":"field","kind":"amulet"},"n":1}),
            &json!({"destroy":"t"}),
        ))
        .unwrap();
    let mut initial = setup(1, json!([]));
    initial["players"]["P1"]["zones"]["hand"] = json!([]);
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"s","card":"unit-follower"}]);
    initial["players"]["P2"]["zones"]["field"] =
        json!([{"id":"enemy","card":"unit-follower"},{"id":"amulet","card":"unit-amulet"}]);
    let mut game = Game::new(
        catalog(),
        &initial,
        &Value::Null,
        &Value::Null,
        "resolution-amulet",
    )
    .unwrap();
    game.load_internal_card("unit-follower", &programs["unit-follower"])
        .unwrap();
    game.load_internal_card("unit-amulet", &card(vec![]))
        .unwrap();
    let question = awaiting(
        game.activate_internal_card("s", AbilityId(1), PlayerId { seat: 1 })
            .unwrap(),
    );
    assert!(matches!(&question.domain, InputDomain::Targets(domain) if domain.members.len() == 1));
    let before = format!("{game:?}");
    game.answer_internal_card(question.actor, question.token, Answer::Targets(vec![99]))
        .unwrap_err();
    assert!(
        format!("{game:?}") == before,
        "invalid answers preserve authority state"
    );
    resolved(
        game.answer_internal_card(question.actor, question.token, Answer::Targets(vec![0]))
            .unwrap(),
    );
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(state["P2"]["field"], json!(["enemy"]));
    assert_eq!(state["P2"]["cemetery"], json!(["amulet"]));
}

#[test]
fn resolution_choice_rejects_hidden_sources_invalid_actors_and_optional_instructions() {
    for choice in [
        json!({"bind":"t","from":{"who":"opp","zone":"hand"},"n":1}),
        json!({"bind":"t","from":{"who":"opp","zone":"field"},"n":1,"may":true}),
        json!({"bind":"t","from":{"who":"opp","zone":"field"},"n":0}),
    ] {
        lowerer()
            .lower(&tree(&choice, &json!({"destroy":"t"})))
            .unwrap_err();
    }
}

#[test]
fn resolution_choice_cannot_replace_an_existing_observation_binding() {
    let choice = json!({"bind":"t","from":{"who":"opp","zone":"field"},"n":1});
    let mut duplicate = tree(&choice, &json!({"destroy":"t"}));
    duplicate["cards"]["unit-follower"]["abilities"][0]["activate"]["do"] = json!([
        {"look":{"top":{"who":"self","n":1},"bind":"t"}},
        {"choose":choice},
        {"destroy":"t"}
    ]);
    let error = lowerer().lower(&duplicate).unwrap_err();
    assert_eq!(error.code, "unsupported_construct");
}

#[test]
fn optional_body_can_choose_targets_but_cannot_export_a_conditional_binding() {
    let mut input = tree(
        &json!({"bind":"outer","from":{"who":"opp","zone":"field","kind":"follower"},"upto":1}),
        &json!({"optional":{"do":[
            {"choose":{"bind":"inner","from":{"who":"opp","zone":"field","kind":"follower"},"upto":1}},
            {"damage":{"to":"inner","n":1}}
        ]}}),
    );
    lowerer().lower(&input).unwrap();
    input["cards"]["unit-follower"]["abilities"][0]["activate"]["do"]
        .as_array_mut()
        .unwrap()
        .push(json!({"damage":{"to":"inner","n":1}}));
    assert!(
        lowerer().lower(&input).is_err(),
        "declined optional body cannot provide an outer binding"
    );
}

#[test]
fn optional_can_move_an_inherited_look_receipt_but_cannot_invent_one() {
    let mut document = tree(
        &json!({"bind":"target","from":{"who":"opp","zone":"field","kind":"follower"},"upto":1}),
        &json!({"life":{"who":"self","delta":1}}),
    );
    document["cards"]["unit-follower"]["abilities"][0]["activate"]["do"] = json!([
        {"look":{"top":{"who":"self","n":1},"bind":"seen"}},
        {"optional":{"do":[{"move":{"ref":{"in":"seen"},"to":"cemetery"}}]}}
    ]);
    lowerer().lower(&document).unwrap();
    let mut foreign = document.clone();
    foreign["cards"]["unit-follower"]["abilities"][0]["activate"]["do"] = json!([
        {"destroy":{"ref":{"who":"opp","zone":"field","kind":"follower"},"result":"moved"}},
        {"optional":{"do":[{"move":{"ref":{"in":{"objects_of":"moved","view":"before"}},"to":"cemetery"}}]}}
    ]);
    let mut producer_only = foreign.clone();
    producer_only["cards"]["unit-follower"]["abilities"][0]["activate"]["do"]
        .as_array_mut()
        .unwrap()
        .pop();
    lowerer().lower(&producer_only).unwrap();
    lowerer().lower(&foreign).unwrap_err();
    document["cards"]["unit-follower"]["abilities"][0]["activate"]["do"][1]["optional"]["do"][0]
        ["move"]["ref"]["in"] = json!("unseen");
    lowerer().lower(&document).unwrap_err();
}

#[test]
fn player_question_may_and_resolution_alternative_keep_the_original_answers() {
    use crate::player_pipeline::{answer, question, selected_answer};
    use sve_engine::game::player::{DecisionShape, QuestionShape, SubmissionKind, Viewer};

    let mut input = tree(
        &json!({"bind":"outer","from":{"who":"opp","zone":"field","kind":"follower"},"upto":1}),
        &json!({"optional":{"do":[
            {"choose":{"bind":"inner","from":{"who":"opp","zone":"field","kind":"follower"},"n":1}}
        ],"then":[
            {"either":{"options":[
                [{"damage":{"to":"inner","n":1}}],
                [{"damage":{"to":"inner","n":2}}]
            ]}}
        ]}}),
    );
    input["cards"]["unit-follower"]["abilities"][0]["activate"]["do"]
        .as_array_mut()
        .unwrap()
        .remove(0);
    let programs = lowerer().lower(&input).unwrap();
    for accept in [false, true] {
        let mut initial = setup(1, json!([]));
        initial["players"]["P1"]["zones"]["hand"] = json!([]);
        initial["players"]["P1"]["pp"] = json!({"current":10,"max":10});
        initial["players"]["P1"]["zones"]["field"] =
            json!([{"id":"source","card":"unit-follower"}]);
        initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"unit-follower"}]);
        let mut game = Game::new(
            catalog(),
            &initial,
            &Value::Null,
            &Value::Null,
            "nested-optional",
        )
        .unwrap();
        game.load_internal_card("unit-follower", &programs["unit-follower"])
            .unwrap();
        game.activate_internal_card("source", AbilityId(1), PlayerId { seat: 1 })
            .unwrap();
        game.advance_player_input();
        let may = question(&game, Viewer::P1);
        assert_eq!(may.shape, QuestionShape::Decision(DecisionShape::May));
        assert_eq!(
            answer(
                &mut game,
                Viewer::P1,
                selected_answer(&may.shape, &[], accept)
            )
            .kind,
            SubmissionKind::Applied
        );
        if accept {
            let target = question(&game, Viewer::P1);
            let QuestionShape::Decision(DecisionShape::Targets(domain)) = &target.shape else {
                panic!("inner target")
            };
            assert_eq!(domain.members.len(), 1);
            assert_eq!(
                answer(
                    &mut game,
                    Viewer::P1,
                    selected_answer(&target.shape, &[domain.members[0].handle], true)
                )
                .kind,
                SubmissionKind::Applied
            );
            let alternative = question(&game, Viewer::P1);
            let QuestionShape::Decision(DecisionShape::ResolutionAlternative {
                modes,
                cardinality,
                count,
            }) = &alternative.shape
            else {
                panic!("resolution alternative")
            };
            assert_eq!(modes.as_slice(), &[ModeId(1), ModeId(2)]);
            assert_eq!(cardinality.minimum, Nat(1));
            assert_eq!(*count, Nat(1));
            assert_eq!(
                answer(
                    &mut game,
                    Viewer::P1,
                    selected_answer(&alternative.shape, &[modes[1].0], true)
                )
                .kind,
                SubmissionKind::Applied
            );
        }
        assert!(game.internal_decision(View::Referee).is_none());
        assert_eq!(
            game.projection(View::Referee).unwrap()["objects"]["enemy"]["damage"],
            u8::from(accept) * 2
        );
    }
}
