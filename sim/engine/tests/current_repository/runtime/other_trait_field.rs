use super::*;

fn position(card: &str, seat: &str) -> Value {
    let mut initial = draw_position();
    let opponent = if seat == "P1" { "P2" } else { "P1" };
    initial["turn"]["active"] = json!(seat);
    initial["players"][seat]["zones"]["hand"] = json!([{"id":"source","card":card}]);
    initial["players"][seat]["zones"]["deck"] = json!([
        {"id":"first","card":"BP01-037"},{"id":"second","card":"BP01-037"}
    ]);
    initial["players"][opponent]["zones"]["field"] = json!([{"id":"enemy","card":"BP04-117"}]);
    initial
}

fn trigger(game: &mut Game, card: &str) -> CardPlay {
    let question = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &question.domain else {
        panic!("printed pending trigger");
    };
    assert_eq!(options.len(), 1_usize, "one printed trigger is pending");
    assert_eq!(
        options[0].card, card,
        "the actual printing supplies the trigger"
    );
    game.answer_internal_card(
        question.actor,
        question.token,
        Answer::Pending(options[0].handle),
    )
    .unwrap()
}

fn target(game: &mut Game, play: CardPlay) -> CardPlay {
    let CardPlay::Awaiting(question) = play else {
        panic!("formal target precedes the condition");
    };
    let InputDomain::Targets(domain) = &question.domain else {
        panic!("opposing follower target");
    };
    let handle = domain
        .members
        .iter()
        .find(|member| member.card.as_deref() == Some("BP04-117"))
        .unwrap()
        .handle;
    game.answer_internal_card(question.actor, question.token, Answer::Targets(vec![]))
        .unwrap_err();
    game.answer_internal_card(
        question.actor,
        question.token,
        Answer::Targets(vec![handle]),
    )
    .unwrap()
}

#[test]
fn other_trait_field_bp14_048_real_evolution_targets_before_drawing_and_discarding() {
    for enemy in [false, true] {
        let mut initial = position("BP14-047", "P1");
        initial["players"]["P1"]["zones"]["hand"] = json!([]);
        initial["players"]["P1"]["zones"]["field"] = json!([{"id":"source","card":"BP14-047"}]);
        initial["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"form","card":"BP14-048"}]);
        if !enemy {
            initial["players"]["P2"]["zones"]["field"] = json!([]);
        }
        let mut game = game(&initial);
        let step = game
            .internal_rule_action(
                &json!({"do":"evolve","source":"source","evolve_card":"form","pay":{"pp":1_u8}}),
            )
            .unwrap();
        assert_eq!(step.outcome, "resolved");
        let play = trigger(&mut game, "BP14-048");
        if enemy {
            let CardPlay::Awaiting(discard) = target(&mut game, play) else {
                panic!("draw precedes a private discard choice");
            };
            let before = game.projection(View::Referee).unwrap();
            assert_eq!(before["P1"]["hand"], json!(["first"]));
            assert_eq!(before["objects"]["enemy"]["damage"], 3_u8);
            let InputDomain::Targets(domain) = &discard.domain else {
                panic!("private hand discard");
            };
            assert_eq!(domain.members.len(), 1_usize);
            resolved(
                game.answer_internal_card(
                    discard.actor,
                    discard.token,
                    Answer::Targets(vec![domain.members[0].handle]),
                )
                .unwrap(),
            );
        } else {
            assert!(
                matches!(play, CardPlay::Cancelled),
                "Q1908: no target means no draw or discard"
            );
        }
        let state = game.projection(View::Referee).unwrap();
        assert_eq!(state["P1"]["pp"]["current"], 9_u8);
        assert_eq!(state["P1"]["hand"], json!([]));
        assert_eq!(
            state["P1"]["deck"],
            if enemy {
                json!(["second"])
            } else {
                json!(["first", "second"])
            }
        );
        if enemy {
            assert_eq!(state["objects"]["enemy"]["damage"], 3_u8);
            assert_eq!(state["P1"]["cemetery"], json!(["first"]));
        }
    }
}
