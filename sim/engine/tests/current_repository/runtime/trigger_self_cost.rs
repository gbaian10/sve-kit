use super::*;

fn position(card: &str, acted: bool) -> Value {
    let mut value = draw_position();
    value["players"]["P1"]["zones"]["field"] =
        json!([{"id":"source","card":card,"state":{"acted":acted}}]);
    value["players"]["P1"]["zones"]["deck"] = json!([{"id":"drawn","card":"BP01-171"}]);
    value["players"]["P2"]["zones"]["field"] = json!([]);
    value
}

fn pending(game: &mut Game) -> CardPlay {
    if game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
        game.resume_internal_card().unwrap();
    }
    let question = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &question.domain else {
        panic!("pending trigger")
    };
    game.answer_internal_card(
        question.actor,
        question.token,
        Answer::Pending(options[0].handle),
    )
    .unwrap()
}

fn pay(game: &mut Game, play: CardPlay, accept: bool) -> Activation {
    let CardPlay::Awaiting(cost) = play else {
        panic!("resolution payment")
    };
    assert_eq!(
        cost.domain,
        InputDomain::OptionalCost,
        "payment is a resolution decision"
    );
    let before = format!("{game:?}");
    game.answer_internal_card(
        PlayerId { seat: 2 },
        cost.token,
        Answer::OptionalCost(accept),
    )
    .unwrap_err();
    assert_eq!(
        format!("{game:?}"),
        before,
        "a wrong actor cannot change the waiting authority"
    );
    let activation = resolved(
        game.answer_internal_card(cost.actor, cost.token, Answer::OptionalCost(accept))
            .unwrap(),
    );
    assert!(
        activation
            .progress
            .facts
            .iter()
            .any(|fact| matches!(fact, Fact::AbilityPlayed { .. })),
        "declining a resolution payment preserves the ability play"
    );
    activation
}

#[test]
fn bp09_092_healing_trigger_acts_only_a_standing_source_and_can_be_declined() {
    for card in ["BP09-092", "PR-320"] {
        for (acted, accept) in [(false, true), (false, false), (true, true)] {
            let mut game = with_producer(
                &position(card, acted),
                Action::Life {
                    player: PlayerRef::Controller {},
                    change: NumericChange::Add {
                        amount: Expr::Literal(Int(1)),
                    },
                },
            );
            activate(&mut game, "P1");
            let CardPlay::Awaiting(target) = pending(&mut game) else {
                panic!("target before resolution payment")
            };
            let InputDomain::Targets(domain) = &target.domain else {
                panic!("recipient")
            };
            let play = game
                .answer_internal_card(
                    target.actor,
                    target.token,
                    Answer::Targets(vec![domain.members[0].handle]),
                )
                .unwrap();
            pay(&mut game, play, accept);
            let state = game.projection(View::Referee).unwrap();
            assert_eq!(
                state["objects"]["source"]["acted"],
                acted || accept,
                "only a paid standing source becomes acted"
            );
            assert_eq!(
                state["P2"]["leader"]["life"],
                if accept && !acted { 18_i64 } else { 20_i64 },
                "only successful payment enables the damage"
            );
        }
    }
}
