use super::*;

const PLAYER: PlayerId = PlayerId { seat: 1 };

fn fixture(card: &str, grave: usize) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":card}]);
    initial["players"]["P1"]["zones"]["deck"] = json!([
        {"id":"thief","card":"BP05-029"},
        {"id":"other","card":"BP01-171"},
        {"id":"spare","card":"BP05-029"},
        {"id":"tail","card":"BP01-171"}
    ]);
    initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"BP01-080"}]);
    initial["players"]["P2"]["zones"]["cemetery"] = json!(
        (0..grave)
            .map(|n| json!({"id":format!("grave{n}"),"card":"BP01-171"}))
            .collect::<Vec<_>>()
    );
    initial
}

fn finish(game: &mut Game, mut play: CardPlay, modes: &[ModeId], take: bool) {
    while let CardPlay::Awaiting(question) = play {
        let answer = match &question.domain {
            InputDomain::Modes { .. } => Answer::Modes(modes.to_vec()),
            InputDomain::Targets(domain) => {
                if domain.members.iter().any(|member| member.player.seat == 2) {
                    assert_eq!(
                        domain.members.len(),
                        1,
                        "only the printed target or named cost material is eligible"
                    );
                } else {
                    assert!(
                        domain
                            .members
                            .iter()
                            .all(|member| member.card.as_deref() == Some("BP05-029")),
                        "only observed thieves can be selected"
                    );
                }
                Answer::Targets(
                    domain
                        .members
                        .iter()
                        .take(if domain.members.iter().any(|m| m.player.seat == 2) {
                            1
                        } else {
                            usize::from(take)
                        })
                        .map(|member| member.handle)
                        .collect(),
                )
            }
            InputDomain::Order(cards) => {
                Answer::Order(cards.iter().rev().map(|card| card.handle).collect())
            }
            InputDomain::CostMaterials(domain) => {
                assert_eq!(
                    domain.members.len(),
                    1,
                    "only the printed target or named cost material is eligible"
                );
                Answer::CostMaterials(vec![domain.members[0].handle])
            }
            _ => panic!("unexpected Octrice question"),
        };
        play = game
            .answer_internal_card(question.actor, question.token, answer)
            .unwrap();
    }
    while game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
        game.resume_internal_card().unwrap();
    }
}

#[test]
fn afterglow_all_printings_reveal_only_the_chosen_thief_and_order_the_remainder() {
    for card in ["BP15-PR10", "BP15-PR20"] {
        for take in [false, true] {
            let mut game = game(&fixture(card, 0));
            let play = game.play_internal_card("source", PLAYER).unwrap();
            finish(&mut game, play, &[ModeId(2)], take);
            let public = game.projection(View::P2).unwrap();
            let known = public["known_cards"].as_array().unwrap();
            assert_eq!(
                known.iter().any(|known_card| known_card["id"] == "thief"),
                take
            );
            for id in ["other", "spare", "tail"] {
                assert!(!known.iter().any(|known_card| known_card["id"] == id));
            }
            let state = game.projection(View::Referee).unwrap();
            assert_eq!(
                state["P1"]["hand"],
                if take { json!(["thief"]) } else { json!([]) }
            );
            assert_eq!(
                state["P1"]["deck"],
                if take {
                    json!(["tail", "spare", "other"])
                } else {
                    json!(["tail", "spare", "other", "thief"])
                }
            );
        }
    }
}
