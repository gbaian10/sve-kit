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

fn finish(game: &mut Game, play: CardPlay, accepted: bool, leader: bool) {
    finish_with_target(game, play, accepted, leader, None);
}

fn finish_with_target(
    game: &mut Game,
    mut play: CardPlay,
    accepted: bool,
    leader: bool,
    expected: Option<&str>,
) {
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
                        .find(|m| {
                            expected.map_or_else(
                                || m.card.is_none() == leader,
                                |card| m.card.as_deref() == Some(card),
                            )
                        })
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

#[test]
fn bp02_043_all_printings_buff_only_the_created_attack_golem_after_real_evolution() {
    for form in ["BP02-043", "BP02-P13"] {
        for accepted in [false, true] {
            let mut initial = position("BP02-042", true, 1);
            initial["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"form","card":form}]);
            let mut game = game(&initial);
            assert_eq!(
                game.internal_rule_action(
                    &json!({"do":"evolve","source":"source","evolve_card":"form","pay":{"pp":1_u8}})
                )
                .unwrap()
                .outcome,
                "resolved",
                "the permitted evolution resolves"
            );
            finish(&mut game, CardPlay::Cancelled, accepted, false);
            let view = game.projection(View::Referee).unwrap();
            assert_eq!(count(&view, "field", "攻撃型ゴーレム"), 1);
            let golem = view["P1"]["field"]
                .as_array()
                .unwrap()
                .iter()
                .find(|id| view["objects"][id.as_str().unwrap()]["name"] == "攻撃型ゴーレム")
                .unwrap();
            assert_eq!(
                view["objects"][golem.as_str().unwrap()]["power"],
                if accepted { 5_u8 } else { 3 }
            );
            assert_eq!(view["objects"]["source"]["power"], 4_u8);
        }
    }
}

#[test]
fn bp02_048_lastword_adds_two_to_an_existing_stack() {
    let mut initial = position("BP02-048", true, 3);
    initial["players"]["P2"]["zones"]["field"] = json!([]);
    let mut game = with_producer(
        &initial,
        Action::Destroy {
            objects: subjects(),
        },
    );
    activate(&mut game, "P1");
    finish(&mut game, CardPlay::Cancelled, true, false);
    let view = game.projection(View::Referee).unwrap();
    assert_eq!(
        view["objects"]["soil"]["counters"]["スタックカウンター"], 4_u8,
        "destruction first replaces one Stack, then Lastword adds two"
    );
    assert!(
        view["P1"]["cemetery"]
            .as_array()
            .unwrap()
            .contains(&json!("source"))
    );
}

fn resurrection(base: &str, form: Option<&str>) {
    for accepted in [false, true] {
        let mut initial = position(base, true, 2);
        initial["players"]["P2"]["zones"]["field"] = json!([]);
        if let Some(number) = form {
            initial["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"form","card":number}]);
        }
        let mut game = with_producer(
            &initial,
            Action::Destroy {
                objects: subjects(),
            },
        );
        if form.is_some() {
            assert_eq!(
                game.internal_rule_action(
                    &json!({"do":"evolve","source":"source","evolve_card":"form","pay":{"pp":2_u8}})
                )
                .unwrap()
                .outcome,
                "resolved",
                "the permitted evolution resolves"
            );
        }
        activate(&mut game, "P1");
        finish(&mut game, CardPlay::Cancelled, accepted, false);
        let view = game.projection(View::Referee).unwrap();
        assert_eq!(
            view["P1"]["field"]
                .as_array()
                .unwrap()
                .contains(&json!("source")),
            accepted,
            "Earth payment decides whether the departed source returns"
        );
        if accepted {
            assert_eq!(
                view["objects"]["source"]["power"], 2_u8,
                "the base returns without the evolved face"
            );
            assert!(
                view["objects"]["source"]["evolved_with"].is_null(),
                "returning starts a fresh base generation"
            );
        }
        if form.is_some() {
            assert_eq!(
                view["P1"]["evolve_deck"],
                json!(["form"]),
                "the detached form returns to the evolve deck"
            );
        }
    }
}

#[test]
fn bp04_047_all_printings_pay_earth_to_resurrect_the_base() {
    for card in ["BP04-047", "BP04-P13"] {
        resurrection(card, None);
    }
}

#[test]
fn bp04_048_all_printings_return_the_base_after_evolved_lastword() {
    for form in ["BP04-048", "BP04-P14"] {
        resurrection("BP04-047", Some(form));
    }
}
