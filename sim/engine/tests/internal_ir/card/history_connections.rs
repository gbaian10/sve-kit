use super::*;
use sve_engine::game::internal::ResumeStage;
use sve_engine::game::player::Viewer;

fn consumer(query: &Value, qualify_evolution: bool, destination: &str) -> WellFormedCardProgram {
    let mut tree = equipment_played::tree(
        &json!({"play":{
            "cost_delta":{"if":{"history":query},"delta":-1}
        }}),
        "unit-follower",
    );
    let mut evolution = json!({"evolve":{"cost":{"pp":1}}});
    if qualify_evolution {
        evolution["evolve"]["usable_if"] = json!({"history":query});
    }
    let departure = if destination == "banish" {
        json!({"banish":"this"})
    } else {
        json!({"move":{"ref":"this","to":destination}})
    };
    for (index, head) in [
        evolution,
        json!({"activate":{"cost":{"pp":0},"do":[{"if":{
            "cond":{"history":query},"then":[{"life":{"who":"self","delta":1}}]
        }}]}}),
        json!({"activate":{"cost":{"pp":0},"do":[departure]}}),
    ]
    .into_iter()
    .enumerate()
    {
        let mut entry =
            equipment_played::tree(&head, "unit-follower")["cards"]["unit-follower"]["abilities"]
                [0]
            .clone();
        entry["line"] = json!(index.checked_add(1).unwrap());
        tree["cards"]["unit-follower"]["abilities"]
            .as_array_mut()
            .unwrap()
            .push(entry);
    }
    lowerer()
        .lower(&tree)
        .unwrap()
        .remove("unit-follower")
        .unwrap()
}

fn settle(game: &mut Game) {
    loop {
        if game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
            game.resume_internal_card().unwrap();
        } else if let Some(question) = game.internal_quick_choice().unwrap() {
            game.answer_internal_card(question.actor, question.token, Answer::Quick(None))
                .unwrap();
        } else {
            break;
        }
    }
}

fn depart(game: &mut Game, holder: &str, definition: AbilityId) {
    game.activate_internal_card(holder, definition, PlayerId { seat: 1 })
        .unwrap();
    settle(game);
}

fn initial_game(
    base: &WellFormedCardProgram,
    form: &WellFormedCardProgram,
    subjects: usize,
) -> Game {
    let mut field = vec![json!({"id":"s","card":"unit-follower"})];
    field.extend(
        (0..subjects).map(|index| json!({"id":format!("u{index}"),"card":"unit-follower"})),
    );
    evolution::position_with_zones(
        1,
        base,
        form,
        false,
        &json!({"P1":{"field":field,"hand":[{"id":"discount","card":"unit-follower"}]}}),
    )
}

#[test]
fn named_leave_history_keeps_each_destination_and_repeated_departures_after_replay() {
    use sve_engine::game::player::observation::{HistoryEvent, ObservedZone};
    for (destination, expected) in [
        ("cemetery", ObservedZone::Cemetery),
        ("hand", ObservedZone::Hand),
        ("banish", ObservedZone::Banish),
    ] {
        let repeated = destination == "hand";
        let threshold = if repeated { 2 } else { 1 };
        let query = json!({"event":"left_field","window":"this_turn","who":"self",
            "sel":{"kind":"follower","name":"unit-follower"},"at_least":threshold});
        let program = consumer(&query, false, destination);
        let mut game = initial_game(&program, &card(vec![]), 1);
        let departure = program.card().abilities[2].node.id;
        depart(&mut game, "u0", departure);
        let history = game.observe(Viewer::P1).unwrap().history;
        assert_eq!(
            history
                .subjects
                .iter()
                .filter(|fact| fact.event == HistoryEvent::Leave)
                .count(),
            1
        );
        assert!(
            history
                .subjects
                .iter()
                .filter(|fact| fact.event == HistoryEvent::Leave)
                .all(|fact| fact.destination == Some(expected))
        );
        assert_eq!(
            game.projection(View::Referee).unwrap()["P1"][destination]
                .as_array()
                .unwrap()
                .len(),
            1 + usize::from(repeated)
        );
        assert_eq!(
            cost_observation::preview(&game, Viewer::P1).cost.total_pp,
            Some(i64::from(repeated))
        );
        if repeated {
            game.play_internal_card("u0", PlayerId { seat: 1 }).unwrap();
            settle(&mut game);
            depart(&mut game, "u0", departure);
            let history = game.observe(Viewer::P1).unwrap().history;
            assert_eq!(
                history
                    .subjects
                    .iter()
                    .filter(|fact| fact.event == HistoryEvent::Leave)
                    .count(),
                2
            );
            assert!(
                history
                    .subjects
                    .iter()
                    .filter(|fact| fact.event == HistoryEvent::Leave)
                    .all(|fact| fact.destination == Some(ObservedZone::Hand))
            );
            assert_eq!(
                cost_observation::preview(&game, Viewer::P1).cost.total_pp,
                Some(0)
            );
        }
    }
}
