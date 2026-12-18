use super::*;

fn actor(seat: &str) -> PlayerId {
    PlayerId {
        seat: seat_number(seat),
    }
}

fn enter(game: &mut Game, seat: &str) {
    let CardPlay::Entered(entry) = game.play_internal_card("source", actor(seat)).unwrap() else {
        panic!("the real base enters from hand");
    };
    if matches!(entry.resume, ResumeStage::CheckTiming) {
        game.resume_internal_card().unwrap();
    }
}

fn evolve(game: &mut Game) {
    let step = game
        .internal_rule_action(
            &json!({"do":"evolve","source":"source","evolve_card":"form","pay":{"pp":1_u8}}),
        )
        .unwrap();
    assert_eq!(
        step.outcome, "resolved",
        "the real base pays its printed evolution cost"
    );
    assert!(
        step.events.iter().any(|event| event["kind"] == "進化"
            && event["object"] == "source"
            && event["with"] == "form"),
        "a real evolution event links the two printed cards"
    );
}

fn trigger(game: &mut Game, card: &str) -> CardPlay {
    let question = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &question.domain else {
        panic!("pending trigger");
    };
    let option = options.iter().find(|option| option.card == card).unwrap();
    game.answer_internal_card(
        question.actor,
        question.token,
        Answer::Pending(option.handle),
    )
    .unwrap()
}

fn machine_position(seat: &str, target: bool) -> Value {
    let opponent = if seat == "P1" { "P2" } else { "P1" };
    let mut initial = draw_position();
    initial["turn"]["active"] = json!(seat);
    initial["players"][seat]["zones"]["field"] = json!([]);
    initial["players"][seat]["pp"]["current"] = json!(4_u8);
    initial["players"][seat]["zones"]["hand"] = json!([{"id":"source","card":"BP17-049"}]);
    initial["players"][seat]["zones"]["evolve_deck"] = json!([{"id":"form","card":"BP17-050"}]);
    initial["players"][opponent]["zones"]["field"] = if target {
        json!([{"id":"enemy","card":"BP01-037"}])
    } else {
        json!([])
    };
    initial
}

fn machine_evolution(game: &mut Game, seat: &str, target: bool) {
    enter(game, seat);
    evolve(game);
    let play = trigger(game, "BP17-050");
    if target {
        let CardPlay::Awaiting(question) = play else {
            panic!("formal evolve target");
        };
        let InputDomain::Targets(domain) = &question.domain else {
            panic!("target domain");
        };
        assert_eq!(
            domain.members.len(),
            1,
            "only the opposing follower is a legal target"
        );
        let before = game.projection(View::Referee).unwrap();
        let wrong = PlayerId {
            seat: if seat == "P1" { 2 } else { 1 },
        };
        game.answer_internal_card(
            wrong,
            question.token,
            Answer::Targets(vec![domain.members[0].handle]),
        )
        .unwrap_err();
        assert_eq!(
            game.projection(View::Referee).unwrap(),
            before,
            "a wrong actor cannot change the pending target or state"
        );
        resolved(
            game.answer_internal_card(
                question.actor,
                question.token,
                Answer::Targets(vec![domain.members[0].handle]),
            )
            .unwrap(),
        );
        assert_eq!(
            game.projection(View::Referee).unwrap()["objects"]["enemy"]["damage"],
            2_u8,
            "the evolved card deals its printed two damage"
        );
    } else {
        assert_eq!(
            play,
            CardPlay::Cancelled,
            "without an opposing follower the mandatory trigger is unplayable"
        );
    }
    game.resume_internal_card().unwrap();
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(
        state["objects"]["source"]["evolved_with"], "form",
        "the source remains linked to its real evolved card"
    );
    assert_eq!(
        state[seat]["evolution"],
        json!(["form"]),
        "the real evolved card is linked to its base"
    );
    assert_eq!(
        state[seat]["pp"]["current"], 1_u8,
        "base play and ordinary evolution spend exactly three PP"
    );
}

#[test]
fn bp17_050_moved_to_ex_releases_the_form_without_firing_lastword() {
    let mut game = with_producer(&machine_position("P1", false), movement(OwnerZone::Ex));
    machine_evolution(&mut game, "P1", false);
    activate(&mut game, "P1");
    game.resume_internal_card().unwrap();
    let state = game.projection(View::Referee).unwrap();
    assert!(
        state["P1"]["ex"]
            .as_array()
            .unwrap()
            .contains(&json!("source"))
    );
    assert_eq!(state["P1"]["evolve_deck"], json!(["form"]));
    assert_eq!(state["P1"]["evolution"], json!([]));
    assert!(
        game.internal_pending_choice().unwrap().is_none(),
        "the single departure trigger finishes without duplication"
    );
    assert!(
        state["objects"]
            .as_object()
            .unwrap()
            .values()
            .all(|object| object["card"] != "BP07-T02")
    );
}
