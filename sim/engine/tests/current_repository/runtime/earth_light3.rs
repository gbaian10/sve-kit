use super::*;

fn position(card: &str, field: bool, stacks: u8) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["leader"]["life"] = json!(10_u8);
    initial["players"]["P1"]["zones"]["field"] = json!([]);
    initial["players"]["P1"]["zones"][if field { "field" } else { "hand" }] =
        json!([{"id":"source","card":card}]);
    let own = initial["players"]["P1"]["zones"]["field"]
        .as_array_mut()
        .unwrap();
    if stacks > 0 {
        own.push(
            json!({"id":"soil","card":"BP01-075","state":{"counters":{"stack_counter":stacks}}}),
        );
    }
    initial["players"]["P1"]["zones"]["deck"] = json!([
        {"id":"first","card":"BP01-037"},{"id":"second","card":"BP01-037"}
    ]);
    initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"BP01-097"}]);
    initial
}

fn game(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "earth-light3",
    )
    .unwrap()
}

fn finish(game: &mut Game, mut play: CardPlay, accepted: bool, leader: bool) {
    loop {
        while let CardPlay::Awaiting(question) = play {
            let answer = match &question.domain {
                InputDomain::OptionalCost => Answer::OptionalCost(accepted),
                InputDomain::CostMaterials(domain) => {
                    assert!(accepted, "declining Earth Rite never selects materials");
                    assert_eq!(domain.members.len(), 1, "only the own field Stack can pay");
                    Answer::CostMaterials(vec![domain.members[0].handle])
                }
                InputDomain::Targets(domain) => {
                    let target = domain
                        .members
                        .iter()
                        .find(|m| m.card.is_none() == leader)
                        .unwrap();
                    Answer::Targets(vec![target.handle])
                }
                InputDomain::WardEntry { .. } => Answer::WardEntry(false),
                _ => panic!("unexpected printed decision"),
            };
            play = game
                .answer_internal_card(question.actor, question.token, answer)
                .unwrap();
        }
        if game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
            game.resume_internal_card().unwrap();
        }
        let Some(pending) = game.internal_pending_choice().unwrap() else {
            break;
        };
        let InputDomain::Pending(options) = &pending.domain else {
            panic!("printed pending ability");
        };
        play = game
            .answer_internal_card(
                pending.actor,
                pending.token,
                Answer::Pending(options[0].handle),
            )
            .unwrap();
    }
}

fn play(game: &mut Game, accepted: bool, leader: bool) {
    let action = game.play_internal_card("source", actor()).unwrap();
    finish(game, action, accepted, leader);
}

#[test]
fn bp22_044_all_printings_replace_a_fully_consumed_stack_or_increase_the_survivor() {
    for card in ["BP22-044", "BP22-P22"] {
        for initial_stack in [2_u8, 3] {
            let mut game = game(&position(card, false, initial_stack));
            play(&mut game, true, false);
            let action = activate_printed(&mut game, card);
            finish(&mut game, action, true, false);
            let view = game.projection(View::Referee).unwrap();
            assert_eq!(view["objects"]["source"]["acted"], true);
            if initial_stack == 2 {
                assert_eq!(view["P1"]["cemetery"], json!(["soil"]));
                assert_eq!(count(&view, "field", "大地の魔片"), 1);
                let shard = view["P1"]["field"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|id| view["objects"][id.as_str().unwrap()]["name"] == "大地の魔片")
                    .unwrap()
                    .as_str()
                    .unwrap();
                assert_eq!(
                    view["objects"][shard]["counters"]["スタックカウンター"],
                    6_u8
                );
            } else {
                assert_eq!(view["P1"]["cemetery"], json!([]));
                assert_eq!(
                    view["objects"]["soil"]["counters"]["スタックカウンター"],
                    7_u8
                );
                assert_eq!(count(&view, "field", "大地の魔片"), 0);
            }
        }
    }
}
