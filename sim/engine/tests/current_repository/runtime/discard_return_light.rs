use super::event_cemetery::finish_checks;
use super::*;

fn position() -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["leader"]["class"] = json!("ドラゴン");
    initial["players"]["P1"]["leader"]["life"] = json!(15_u8);
    initial["players"]["P1"]["zones"]["field"] = json!([]);
    initial["players"]["P1"]["zones"]["deck"] = json!([
        {"id":"draw0","card":"BP01-171"},
        {"id":"draw1","card":"BP01-171"},
        {"id":"tail","card":"BP01-171"}
    ]);
    initial["players"]["P2"]["zones"]["field"] =
        json!([{"id":"enemy","card":"BP20-111"}]);
    initial
}

fn board(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "discard-return-light",
    )
    .unwrap()
}

#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "These printed cards ask only payment, one material, a target, or May."
)]
fn finish(game: &mut Game, mut play: CardPlay, preferred: Option<&str>, accept: bool) {
    while let CardPlay::Awaiting(question) = play {
        let answer = match &question.domain {
            InputDomain::OptionalCost => Answer::OptionalCost(accept),
            InputDomain::Integer(bounds) => {
                assert_eq!(bounds.minimum, Nat(0), "the printed May permits declining");
                assert_eq!(bounds.maximum, Some(Nat(1)), "the printed May permits one acceptance");
                Answer::Integer(Nat(u64::from(accept)))
            }
            InputDomain::CostMaterials(domain) | InputDomain::Targets(domain) => {
                assert_eq!(domain.cardinality.minimum, Nat(1), "the printed cost or target requires one member");
                assert_eq!(domain.cardinality.maximum, Some(Nat(1)), "the printed cost or target accepts only one member");
                let member = domain
                    .members
                    .iter()
                    .find(|member| {
                        preferred.is_none_or(|number| member.card.as_deref() == Some(number))
                    })
                    .unwrap();
                if matches!(question.domain, InputDomain::CostMaterials(_)) {
                    Answer::CostMaterials(vec![member.handle])
                } else {
                    Answer::Targets(vec![member.handle])
                }
            }
            _ => panic!("unexpected printed choice: {:?}", question.domain),
        };
        play = game
            .answer_internal_card(question.actor, question.token, answer)
            .unwrap();
    }
    assert!(matches!(play, CardPlay::Entered(_) | CardPlay::Resolved(_)), "the complete printed action enters or resolves");
    finish_checks(game);
}

fn pending(game: &mut Game, number: &str, line: u64) -> CardPlay {
    finish_checks(game);
    let question = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &question.domain else {
        panic!("a printed pending occurrence");
    };
    let option = options
        .iter()
        .find(|option| option.card == number && option.line == line)
        .unwrap();
    game.answer_internal_card(
        question.actor,
        question.token,
        Answer::Pending(option.handle),
    )
    .unwrap()
}

#[test]
fn every_supremacy_print_requires_its_own_mazelbeine_then_pays_one_from_ex_and_draws_two() {
    for number in ["BP20-120", "BP20-P59"] {
        for present in [false, true] {
            let mut initial = position();
            initial["players"]["P1"]["zones"]["field"] = if present {
                json!([{"id":"flute","card":"BP02-054"},{"id":"named","card":"BP20-111"}])
            } else {
                json!([{"id":"flute","card":"BP02-054"}])
            };
            initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":number}]);
            let mut game = board(&initial);
            let activated = game.activate_internal_card("flute", activation("BP02-054"), PlayerId { seat: 1 }).unwrap();
            finish(&mut game, activated, Some(number), true);
            let discarded = pending(&mut game, number, 1);
            finish(&mut game, discarded, None, true);
            let before = game.projection(View::Referee).unwrap();
            assert_eq!(before["P1"]["cemetery"], if present { json!([]) } else { json!(["source"]) }, "the opponent's Mazelbeine cannot satisfy the own-field condition");
            if present {
                assert!(before["P1"]["ex"].as_array().unwrap().contains(&json!("source")));
                let replayed = game.play_internal_card("source", PlayerId { seat: 1 }).unwrap();
                finish(&mut game, replayed, None, true);
                let after = game.projection(View::Referee).unwrap();
                assert_eq!(after["P1"]["pp"]["current"], 9_u8, "the three-cost spell pays one only when played from EX");
                assert_eq!(after["P1"]["hand"], json!(["draw0", "draw1"]));
                assert_eq!(after["P1"]["deck"], json!(["tail"]));
                assert_eq!(after["P1"]["cemetery"], json!(["source"]));
            }
            assert!(game.internal_pending_choice().unwrap().is_none());
        }
    }
}
