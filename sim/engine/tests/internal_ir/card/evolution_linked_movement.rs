use super::*;
use sve_engine::game::internal::Fact;

pub(super) fn tree(heads: &[(&str, Value)]) -> Value {
    let mut tree = fanfare::expanded::tree().clone();
    let template = tree["cards"]["BP08-038"]["abilities"][0].clone();
    let abilities = heads
        .iter()
        .enumerate()
        .map(|(index, (head, body))| {
            let mut entry = template.clone();
            entry.as_object_mut().unwrap().remove("fanfare");
            entry["line"] = json!(index.saturating_add(1));
            entry[*head] = body.clone();
            entry
        })
        .collect::<Vec<_>>();
    let meta = tree["cards"]["BP08-038"]["meta"].clone();
    tree["cards"] = json!({"unit-follower":{"meta":meta,"abilities":abilities}});
    tree
}

pub(super) fn loaded(initial: &Value, program: &WellFormedCardProgram) -> Game {
    let mut game = Game::new(
        catalog(),
        initial,
        &Value::Null,
        &Value::Null,
        "linked-movement",
    )
    .unwrap();
    game.load_internal_card("unit-follower", program).unwrap();
    game
}

#[test]
fn public_ex_uses_owner_and_keeps_other_link_families_closed() {
    let programs = lowerer().lower(&tree(&[("activate", json!({
        "cost":{"pp":0},
        "targets":[{"bind":"victim","from":{"who":"opp","zone":"field","kind":"follower"},"n":1}],
        "do":[{"move":{"ref":"victim","to":"ex"}}]
    }))])).unwrap();
    let program = &programs["unit-follower"];
    let ability = program.card().abilities[0].node.id;
    for owner in [1_u32, 2] {
        for other_link in [false, true] {
            let mut initial = setup(1, json!([]));
            initial["players"]["P1"]["zones"]["hand"] = json!([]);
            initial["players"]["P1"]["zones"]["field"] = json!([{"id":"s","card":"unit-follower"}]);
            initial["players"]["P2"]["zones"]["field"] = json!([{
                "id":"victim","card":"unit-follower","owner":format!("P{owner}"),
                "state":{"links":if other_link {json!({"race":[]})} else {Value::Null}}
            }]);
            let mut game = loaded(&initial, program);
            let before = game.projection(View::Referee).unwrap();
            let CardPlay::Awaiting(question) = game
                .activate_internal_card("s", ability, PlayerId { seat: 1 })
                .unwrap()
            else {
                panic!("target question");
            };
            let answer =
                game.answer_internal_card(question.actor, question.token, Answer::Targets(vec![0]));
            if other_link {
                answer.unwrap_err();
                assert_eq!(game.projection(View::Referee).unwrap(), before);
            } else {
                let moved = resolved(answer.unwrap());
                assert!(moved.progress.facts.iter().any(|fact| matches!(fact, Fact::Movement(member)
                if member.movement.actual_to == Some(RuntimeZoneRef { player: PlayerId {seat:owner}, kind:ZoneKind::Ex }) && member.movement.requested_to == RuntimeZoneRef {player:PlayerId {seat:owner}, kind:ZoneKind::Ex})));
                let state = game.projection(View::Referee).unwrap();
                assert_eq!(state[format!("P{owner}")]["ex"], json!(["victim"]));
                assert_eq!(state[if owner == 1 { "P2" } else { "P1" }]["ex"], json!([]));
                assert_eq!(state["P2"]["field"], json!([]));
            }
        }
    }
}
