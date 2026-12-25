use super::*;

const PLAYER: PlayerId = PlayerId { seat: 1 };

#[test]
fn fairy_fanfare_resolves_with_or_without_its_original_field_object() {
    for fairy in ["BP03-018", "BP03-022"] {
        for remains in [true, false] {
            let mut initial = position_with_source("BP17-066", "hand");
            initial["players"]["P1"]["zones"]["field"] = json!([{"id":"keeper","card":"BP03-033"}]);
            initial["players"]["P1"]["zones"]["deck"] = json!([
                {"id":"mammoth","card":"BP06-107"}, {"id":"fairy","card":fairy}
            ]);
            initial["players"]["P2"]["zones"]["field"] = json!([
                {"id":"enemy","card":"BP01-037"}, {"id":"other-enemy","card":"BP01-006"}
            ]);
            let mut game = game(&initial);
            let choice = await_card_choice(game.play_internal_card("source", PLAYER).unwrap());
            let InputDomain::Targets(domain) = &choice.domain else {
                panic!("the spell chooses followers from the deck");
            };
            assert_eq!(domain.members.len(), 2);
            let play = game
                .answer_internal_card(
                    choice.actor,
                    choice.token,
                    Answer::Targets(domain.members.iter().map(|member| member.handle).collect()),
                )
                .unwrap();
            resolved(accept(&mut game, play));
            finish_checks(&mut game);

            if remains {
                resolved(resolve_pending_card(&mut game, fairy));
                finish_checks(&mut game);
            }
            let mammoth = resolve_pending_card(&mut game, "BP06-107");
            let keep = if remains { fairy } else { "BP03-033" };
            let opponent = choose_card_by_number(&mut game, mammoth, keep);
            resolved(choose_card_by_number(&mut game, opponent, "BP01-037"));
            finish_checks(&mut game);
            if !remains {
                resolved(resolve_pending_card(&mut game, fairy));
                finish_checks(&mut game);
            }
            let lastword = resolve_pending_card(&mut game, "BP06-107");
            admission_fixture::finish(&mut game, lastword);
            finish_checks(&mut game);

            let state = game.projection(View::Referee).unwrap();
            assert_eq!(game.internal_card_stage(), None);
            assert_eq!(state["turn"]["phase"], "main");
            assert_eq!(
                state["P1"]["field"],
                if remains {
                    json!(["fairy"])
                } else {
                    json!(["keeper"])
                }
            );
            assert_eq!(
                state["P1"]["cemetery"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("fairy")),
                !remains
            );
            assert_eq!(
                state["objects"]["fairy"]["counters"]["童話カウンター"]
                    .as_u64()
                    .unwrap_or(0),
                u64::from(remains)
            );
        }
    }
}

#[test]
fn pending_croche_fanfare_does_not_put_counters_on_the_returned_follower() {
    let mut initial = position_with_source("BP17-066", "hand");
    initial["players"]["P1"]["construction"] = json!("title");
    initial["players"]["P1"]["title_code"] = json!("princess_connect_re_dive");
    initial["players"]["P1"]["zones"]["field"] = json!([
        {"id":"keeper","card":"BP01-171"}, {"id":"prince","card":"BP18-094"}
    ]);
    initial["players"]["P1"]["zones"]["deck"] = json!([
        {"id":"mammoth","card":"BP06-107"}, {"id":"croche","card":"CP04-115"}
    ]);
    initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"BP01-037"}]);
    let mut game = game(&initial);
    let choice = await_card_choice(game.play_internal_card("source", PLAYER).unwrap());
    let InputDomain::Targets(domain) = &choice.domain else {
        panic!("the spell chooses followers from the deck");
    };
    assert_eq!(domain.members.len(), 2);
    let play = game
        .answer_internal_card(
            choice.actor,
            choice.token,
            Answer::Targets(domain.members.iter().map(|member| member.handle).collect()),
        )
        .unwrap();
    resolved(accept(&mut game, play));
    finish_checks(&mut game);

    let mammoth = resolve_pending_card(&mut game, "BP06-107");
    let opponent = choose_card_by_number(&mut game, mammoth, "BP01-171");
    resolved(choose_card_by_number(&mut game, opponent, "BP01-037"));
    finish_checks(&mut game);
    let departed = game.projection(View::Referee).unwrap();
    assert!(
        departed["P1"]["cemetery"]
            .as_array()
            .unwrap()
            .contains(&json!("croche"))
    );

    let prince = resolve_pending_card(&mut game, "BP18-094");
    resolved(choose_card_by_number(&mut game, prince, "CP04-115"));
    finish_checks(&mut game);
    let returned = game.projection(View::Referee).unwrap();
    assert_eq!(returned["P1"]["field"], json!(["keeper", "croche"]));
    assert_ne!(
        returned["objects"]["croche"]["generation"],
        departed["objects"]["croche"]["generation"]
    );

    resolved(resolve_pending_card(&mut game, "CP04-115"));
    finish_checks(&mut game);
    let after_original = game.projection(View::Referee).unwrap();
    assert_eq!(
        after_original["objects"]["croche"]["counters"]["バッテリーカウンター"]
            .as_u64()
            .unwrap_or(0),
        0
    );

    resolved(resolve_pending_card(&mut game, "CP04-115"));
    finish_checks(&mut game);
    let lastword = resolve_pending_card(&mut game, "BP06-107");
    admission_fixture::finish(&mut game, lastword);
    finish_checks(&mut game);
    let settled = game.projection(View::Referee).unwrap();
    assert_eq!(
        settled["objects"]["croche"]["counters"]["バッテリーカウンター"],
        7_u8
    );
    assert_eq!(settled["turn"]["phase"], "main");
    assert!(game.internal_pending_choice().unwrap().is_none());
}

fn definition(number: &str, line: u32) -> AbilityId {
    selection().current[number]
        .program
        .card()
        .abilities
        .iter()
        .find(|entry| entry.source.line == line)
        .unwrap()
        .node
        .id
}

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

pub(super) fn trigger(game: &mut Game, number: &str, line: u64, accept: bool) {
    let question = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &question.domain else {
        panic!("pending trigger")
    };
    let chosen = options
        .iter()
        .find(|entry| entry.card == number && entry.line == line)
        .unwrap();
    let play = game
        .answer_internal_card(
            question.actor,
            question.token,
            Answer::Pending(chosen.handle),
        )
        .unwrap();
    finish(game, play, accept);
    finish_checks(game);
}

pub(super) fn departed(number: &str, counter: &str, count: u8) -> Game {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["hand"] = json!([]);
    initial["players"]["P1"]["zones"]["field"] = json!([
        {"id":"killer","card":"BP03-004","state":{"counters":{"童話カウンター":1_u8}}}
    ]);
    initial["players"]["P2"]["zones"]["hand"] = json!([]);
    initial["players"]["P2"]["zones"]["field"] = json!([
        {"id":"victim","card":number,"state":{"counters":{counter:count}}}
    ]);
    initial["players"]["P2"]["zones"]["deck"] = json!([
        {"id":"first","card":"BP01-037"}, {"id":"second","card":"BP01-037"},
        {"id":"third","card":"BP01-037"}
    ]);
    let mut game = game(&initial);
    let play = game
        .activate_internal_card("killer", definition("BP03-004", 2), PLAYER)
        .unwrap();
    finish(&mut game, play, true);
    finish_checks(&mut game);
    assert_eq!(
        game.projection(View::Referee).unwrap()["P2"]["cemetery"],
        json!(["victim"]),
        "the real opposing Lila destroys the printed source before its trigger"
    );
    game
}

#[test]
fn snow_white_and_printing_use_the_departed_counter_and_return_without_that_counter() {
    for number in ["BP03-090", "BP03-SL17"] {
        for count in [0_u8, 1] {
            let mut game = departed(number, "童話カウンター", count);
            trigger(&mut game, number, 4, true);
            let view = game.projection(View::Referee).unwrap();
            if count == 0 {
                assert_eq!(view["P2"]["cemetery"], json!(["victim"]));
                assert_eq!(view["P2"]["ex"], json!([]));
            } else {
                assert_eq!(view["P2"]["cemetery"], json!([]));
                assert_eq!(view["P2"]["ex"], json!(["victim"]));
                assert_eq!(view["objects"]["victim"]["generation"], 2_u8);
            }
            assert_eq!(
                view["objects"]["victim"]["counters"]["童話カウンター"]
                    .as_u64()
                    .unwrap_or(0),
                0
            );
        }
    }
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
