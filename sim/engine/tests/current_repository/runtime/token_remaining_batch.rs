use super::*;
use sve_engine::game::internal::SearchAnswer;

fn batch_game(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "token-remaining-batch",
    )
    .unwrap()
}

fn finish(game: &mut Game, mut play: CardPlay, choices: &[usize], take: bool) -> CardPlay {
    let mut remaining_choices = choices.iter().copied();
    while let CardPlay::Awaiting(question) = play {
        let answer = if let InputDomain::Modes { modes, .. } = &question.domain {
            let selected = remaining_choices.next().unwrap_or(0);
            Answer::Modes(vec![modes[selected]])
        } else if let InputDomain::Targets(targets) = &question.domain {
            Answer::Targets(
                targets
                    .members
                    .iter()
                    .take(usize::from(take))
                    .map(|member| member.handle)
                    .collect(),
            )
        } else if let InputDomain::Search(search) = &question.domain {
            Answer::Search(SearchAnswer::Ungrouped(
                search
                    .cards
                    .iter()
                    .take(usize::from(take))
                    .map(|card| card.handle)
                    .collect(),
            ))
        } else if let InputDomain::CostMaterials(materials) = &question.domain {
            assert_eq!(
                materials.members.len(),
                1,
                "only the Machine hand card pays"
            );
            Answer::CostMaterials(vec![materials.members.first().unwrap().handle])
        } else if matches!(question.domain, InputDomain::WardEntry { .. }) {
            Answer::WardEntry(false)
        } else if matches!(question.domain, InputDomain::OptionalCost) {
            Answer::OptionalCost(true)
        } else {
            panic!("unexpected printed question");
        };
        play = game
            .answer_internal_card(question.actor, question.token, answer)
            .unwrap();
    }
    play
}

fn enter(game: &mut Game) {
    let play = game.play_internal_card("source", actor()).unwrap();
    assert!(
        matches!(finish(game, play, &[], true), CardPlay::Entered(_)),
        "the real follower enters after payment"
    );
}

fn selected_trigger(game: &mut Game, choices: &[usize], take: bool) {
    let question = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &question.domain else {
        panic!("printed trigger");
    };
    assert_eq!(options.len(), 1, "one printed trigger is pending");
    let play = game
        .answer_internal_card(
            question.actor,
            question.token,
            Answer::Pending(options.first().unwrap().handle),
        )
        .unwrap();
    resolved(finish(game, play, choices, take));
}

#[test]
fn karen_fanfare_adds_the_chosen_cool_card_and_reveals_it_to_the_opponent() {
    for number in ["ECP02-016", "ECP02-SL10"] {
        for take in [false, true] {
            let mut initial = draw_position();
            initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":number}]);
            initial["players"]["P1"]["zones"]["deck"] = json!([
            {"id":"found","card":"ECP02-SL10"},{"id":"below","card":"BP01-037"}]);
            let mut game = batch_game(&initial);
            enter(&mut game);
            selected_trigger(&mut game, &[], take);
            let state = game.projection(View::Referee).unwrap();
            assert_eq!(
                state["P1"]["hand"],
                if take { json!(["found"]) } else { json!([]) }
            );
            assert_eq!(
                state["P1"]["deck"],
                if take {
                    json!(["below"])
                } else {
                    json!(["found", "below"])
                }
            );
            let public = game.projection(View::P2).unwrap();
            let known = public["known_cards"].as_array().unwrap();
            assert_eq!(known.iter().any(|card| card["id"] == "found"), take);
            assert!(!known.iter().any(|card| card["id"] == "below"));
        }
    }
}
