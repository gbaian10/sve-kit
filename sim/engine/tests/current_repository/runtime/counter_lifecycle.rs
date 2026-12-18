use super::*;

const PLAYER: PlayerId = PlayerId { seat: 1 };

fn finish(game: &mut Game, mut play: CardPlay, accept: bool) {
    while let CardPlay::Awaiting(question) = play {
        let answer = match &question.domain {
            InputDomain::Targets(domain) => {
                assert_eq!(
                    domain.members.len(),
                    1,
                    "only the printed recipient is eligible"
                );
                Answer::Targets(vec![domain.members[0].handle])
            }
            InputDomain::Integer(_) => Answer::Integer(Nat(u64::from(accept))),
            InputDomain::OptionalCost => Answer::OptionalCost(accept),
            InputDomain::WardEntry { .. } => Answer::WardEntry(false),
            _ => panic!("unexpected lifecycle decision"),
        };
        play = game
            .answer_internal_card(question.actor, question.token, answer)
            .unwrap();
    }
    assert!(
        !matches!(play, CardPlay::Cancelled),
        "the printed effect completes"
    );
}

fn dormancy_position(number: &str, count: u8) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["hand"] = json!([]);
    initial["players"]["P1"]["zones"]["field"] = json!([]);
    initial["players"]["P2"]["zones"]["field"] = json!([]);
    initial["players"]["P1"]["zones"]["ex"] = json!([
        {"id":"source","card":number,"state":{"counters":{"休眠カウンター":count}}}
    ]);
    initial
}

#[test]
fn aluzard_cannot_play_from_ex_until_dormancy_is_zero_but_can_play_from_hand() {
    for number in ["BP13-071", "BP13-SL15"] {
        let mut blocked = game(&dormancy_position(number, 1));
        let before = format!("{blocked:?}");
        let rejected = blocked.play_internal_card("source", PLAYER).unwrap_err();
        assert!(
            matches!(rejected, EngineFailure::Unsupported(message)
            if message.contains("card play holder, permission or timing")),
            "the printed restriction rejects at the card permission boundary"
        );
        assert!(
            format!("{blocked:?}") == before,
            "a forbidden play preserves authority"
        );
        for zone in ["hand", "ex"] {
            let mut initial = dormancy_position(number, 0);
            initial["players"]["P1"]["zones"]["ex"] = json!([]);
            initial["players"]["P1"]["zones"][zone] = if zone == "ex" {
                json!([{"id":"source","card":number,"state":{"counters":{"休眠カウンター":0_u8}}}])
            } else {
                json!([{"id":"source","card":number}])
            };
            let mut allowed = game(&initial);
            let play = allowed.play_internal_card("source", PLAYER).unwrap();
            finish(&mut allowed, play, true);
            let view = allowed.projection(View::Referee).unwrap();
            assert_eq!(view["P1"]["field"], json!(["source"]));
            assert_eq!(view["P1"]["pp"]["current"], 8_u8);
        }
    }
}

#[test]
fn aluzard_main_trigger_pays_one_and_returns_only_after_the_last_counter_or_can_decline() {
    for number in ["BP13-071", "BP13-SL15"] {
        for (count, accept) in [(0_u8, true), (1, true), (2, true), (1, false)] {
            let mut initial = dormancy_position(number, count);
            initial["turn"]["active"] = json!("P2");
            initial["players"]["P1"]["zones"]["deck"] = json!([
                {"id":"turn-draw","card":"BP01-037"},
                {"id":"remaining","card":"BP01-037"}
            ]);
            let mut game = game(&initial);
            assert_eq!(
                game.internal_rule_action(&json!({"do":"end-phase"}))
                    .unwrap()
                    .outcome,
                "resolved"
            );
            let quick = game.internal_quick_choice().unwrap().unwrap();
            game.answer_internal_card(quick.actor, quick.token, Answer::Quick(None))
                .unwrap();
            let question = game.internal_pending_choice().unwrap().unwrap();
            let InputDomain::Pending(options) = &question.domain else {
                panic!("own main trigger")
            };
            assert_eq!(options.len(), 1);
            assert_eq!(options[0].card, number);
            assert_eq!(options[0].line, 3_u64);
            let mut play = game
                .answer_internal_card(
                    question.actor,
                    question.token,
                    Answer::Pending(options[0].handle),
                )
                .unwrap();
            if let CardPlay::Awaiting(declare) = play {
                assert_eq!(declare.domain, InputDomain::OptionalCost);
                play = game
                    .answer_internal_card(
                        declare.actor,
                        declare.token,
                        Answer::OptionalCost(accept),
                    )
                    .unwrap();
            }
            if count == 0 || !accept {
                assert!(
                    matches!(play, CardPlay::Cancelled),
                    "an unpaid trigger never enters for free"
                );
            } else {
                finish(&mut game, play, true);
            }
            finish_checks(&mut game);
            let view = game.projection(View::Referee).unwrap();
            let enters = count == 1 && accept;
            assert_eq!(
                view["P1"]["field"],
                if enters { json!(["source"]) } else { json!([]) }
            );
            assert_eq!(
                view["P1"]["ex"],
                if enters { json!([]) } else { json!(["source"]) }
            );
            let expected = if accept {
                count.saturating_sub(1)
            } else {
                count
            };
            assert_eq!(
                view["objects"]["source"]["counters"]["休眠カウンター"]
                    .as_u64()
                    .unwrap_or(0),
                u64::from(expected)
            );
        }
    }
}
