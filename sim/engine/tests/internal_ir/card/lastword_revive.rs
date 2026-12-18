use super::evolution_linked_movement::{loaded, tree};
use super::*;
use sve_engine::game::internal::{Fact, InputDomain};

fn board(pp: u8) -> Value {
    let mut initial = setup(1, json!([]));
    initial["players"]["P1"]["pp"]["current"] = json!(pp);
    initial["players"]["P1"]["zones"]["hand"] = json!([]);
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"s","card":"unit-follower"}]);
    initial
}

fn depart(game: &mut Game, ability: AbilityId) {
    resolved(
        game.activate_internal_card("s", ability, PlayerId { seat: 1 })
            .unwrap(),
    );
    game.resume_internal_card().unwrap();
}

fn fire(game: &mut Game, line: u64) -> CardPlay {
    let question = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = question.domain else {
        panic!("Lastword");
    };
    let option = options.iter().find(|option| option.line == line).unwrap();
    game.answer_internal_card(
        question.actor,
        question.token,
        Answer::Pending(option.handle),
    )
    .unwrap()
}

#[test]
fn a_later_move_does_not_let_an_old_lastword_retrieve_the_new_generation() {
    let programs = lowerer()
        .lower(&tree(&[
            (
                "activate",
                json!({"cost":{"pp":0},"do":[{"destroy":"this"}]}),
            ),
            (
                "lastword",
                json!({"do":[{"move":{"ref":"this","to":"ex"}}]}),
            ),
            (
                "lastword",
                json!({"do":[{"move":{"ref":"this","to":"field"}}]}),
            ),
        ]))
        .unwrap();
    let program = &programs["unit-follower"];
    let mut game = loaded(&board(3), program);
    depart(&mut game, program.card().abilities[0].node.id);
    resolved(fire(&mut game, 2));
    game.resume_internal_card().unwrap();
    let before = game.projection(View::Referee).unwrap();
    let stale = resolved(fire(&mut game, 3));
    game.resume_internal_card().unwrap();
    let after = game.projection(View::Referee).unwrap();
    assert_eq!(after["P1"]["ex"], json!(["s"]));
    assert_eq!(after["P1"]["field"], json!([]));
    assert_eq!(after["objects"]["s"], before["objects"]["s"]);
    assert!(
        stale
            .progress
            .facts
            .iter()
            .all(|fact| !matches!(fact, Fact::Movement(_)))
    );
}

#[test]
fn field_return_lowering_does_not_admit_arbitrary_targets_or_other_ability_heads() {
    lowerer()
        .lower(&tree(&[(
            "activate",
            json!({"cost":{"pp":0},"do":[{"move":{"ref":"this","to":"field"}}]}),
        )]))
        .err()
        .unwrap();
    lowerer()
        .lower(&tree(&[(
            "lastword",
            json!({"do":[{"move":{"ref":{"who":"self","zone":"field"},"to":"field"}}]}),
        )]))
        .err()
        .unwrap();
}

#[test]
fn unrestricted_departures_cannot_return_the_holder_to_field_or_ex() {
    for destination in ["field", "ex"] {
        lowerer()
            .lower(&tree(&[(
                "auto",
                json!({
                    "on":{"left_field":{"ref":"this"}},
                    "do":[{"move":{"ref":"this","to":destination}}]
                }),
            )]))
            .unwrap_err();
    }
    lowerer()
        .lower(&tree(&[(
            "auto",
            json!({"on":{"left_field":{"ref":"this"}},"do":[{"banish":"this"}]}),
        )]))
        .unwrap_err();
}

#[test]
fn acted_lastword_entry_initializes_the_arrival_without_an_act_event() {
    let programs = lowerer()
        .lower(&tree(&[
            (
                "activate",
                json!({"cost":{"pp":0},"do":[{"destroy":"this"}]}),
            ),
            (
                "lastword",
                json!({"do":[{"move":{
                    "ref":"this", "to":"field", "acted":true, "result":"returned"
                }}]}),
            ),
        ]))
        .unwrap();
    let program = &programs["unit-follower"];
    let mut game = loaded(&board(3), program);
    depart(&mut game, program.card().abilities[0].node.id);
    let returned = resolved(fire(&mut game, 2));
    game.resume_internal_card().unwrap();
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(state["P1"]["field"], json!(["s"]));
    assert_eq!(state["objects"]["s"]["acted"], true);
    assert_eq!(state["objects"]["s"]["generation"], 2_u8);
    assert!(
        returned
            .progress
            .facts
            .iter()
            .all(|fact| !matches!(fact, Fact::Posture(_)))
    );
}

#[test]
fn entry_posture_cannot_be_silently_ignored_on_other_moves_or_set_to_false() {
    let mut input = tree(&[(
        "lastword",
        json!({"do":[{"move":{"ref":"this","to":"ex"}}]}),
    )]);
    lowerer().lower(&input).unwrap();
    input["cards"]["unit-follower"]["abilities"][0]["lastword"]["do"][0]["move"]["acted"] =
        json!(true);
    lowerer().lower(&input).unwrap_err();
    input["cards"]["unit-follower"]["abilities"][0]["lastword"]["do"][0]["move"] =
        json!({"ref":"this","to":"field","acted":false});
    lowerer().lower(&input).unwrap_err();
}
