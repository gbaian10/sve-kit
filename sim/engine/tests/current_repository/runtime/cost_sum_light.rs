use super::*;
use sve_engine::game::internal::DecisionView;

const PLAYER: PlayerId = PlayerId { seat: 1 };

fn awaiting(play: CardPlay, why: &str) -> DecisionView {
    let CardPlay::Awaiting(question) = play else {
        panic!("{why}");
    };
    question
}

fn handle(question: &DecisionView, card: &str) -> u64 {
    let InputDomain::Targets(domain) = &question.domain else {
        panic!("expected a card choice");
    };
    domain
        .members
        .iter()
        .find(|member| member.card.as_deref() == Some(card))
        .unwrap_or_else(|| panic!("{card} must be a candidate"))
        .handle
}

fn candidates(question: &DecisionView) -> usize {
    let InputDomain::Targets(domain) = &question.domain else {
        panic!("expected a card choice");
    };
    domain.members.len()
}

fn position(card: &str, deck: &Value, cemetery: &Value) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":card}]);
    initial["players"]["P1"]["zones"]["deck"] = deck.clone();
    initial["players"]["P1"]["zones"]["cemetery"] = cemetery.clone();
    initial
}

fn field(game: &Game) -> Value {
    game.projection(View::Referee).unwrap()["P1"]["field"].clone()
}

/// Resolves the returned followers' own entry abilities; nothing here can pay an optional cost.
fn settle(game: &mut Game) {
    loop {
        while game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
            game.resume_internal_card().unwrap();
        }
        let Some(question) = game.internal_pending_choice().unwrap() else {
            return;
        };
        let InputDomain::Pending(options) = &question.domain else {
            panic!("entry trigger");
        };
        let mut step = game
            .answer_internal_card(question.actor, question.token, Answer::Pending(options[0].handle))
            .unwrap();
        while let CardPlay::Awaiting(next) = &step {
            assert!(
                matches!(next.domain, InputDomain::OptionalCost),
                "only the unpayable discard cost may be asked, got {:?}",
                next.domain
            );
            step = game
                .answer_internal_card(next.actor, next.token, Answer::OptionalCost(false))
                .unwrap();
        }
    }
}

fn end_phase(game: &mut Game) {
    assert_eq!(
        game.internal_rule_action(&json!({"do":"end-phase"}))
            .unwrap()
            .outcome,
        "resolved",
        "the controller reaches the end phase"
    );
    loop {
        while let Some(question) = game.internal_pending_choice().unwrap() {
            let InputDomain::Pending(options) = &question.domain else {
                panic!("end trigger");
            };
            resolved(
                game.answer_internal_card(
                    question.actor,
                    question.token,
                    Answer::Pending(options[0].handle),
                )
                .unwrap(),
            );
            game.resume_internal_card().unwrap();
        }
        let Some(quick) = game.internal_quick_choice().unwrap() else {
            break;
        };
        game.answer_internal_card(quick.actor, quick.token, Answer::Quick(None))
            .unwrap();
    }
}

#[test]
fn bp15_050_returned_followers_within_nine_are_destroyed_at_the_end_phase() {
    let cemetery = json!([
        {"id":"two","card":"BP05-046"},
        {"id":"three","card":"BP20-046"},
        {"id":"seven","card":"BP05-035"},
        {"id":"other","card":"BP17-077"}
    ]);
    for printing in ["BP15-050", "BP15-P12"] {
        let mut game = game(&position(printing, &json!([]), &cemetery));
        let question = awaiting(
            game.play_internal_card("source", PLAYER).unwrap(),
            "the spell must declare its cemetery targets",
        );
        assert_eq!(candidates(&question), 3, "only 絶傑 and 魔法使い followers are targets");
        let (two, three, seven) = (
            handle(&question, "BP05-046"),
            handle(&question, "BP20-046"),
            handle(&question, "BP05-035"),
        );
        rejects(&mut game, &question, vec![two, three, seven]);
        resolved(
            game.answer_internal_card(
                question.actor,
                question.token,
                Answer::Targets(vec![two, seven]),
            )
            .unwrap(),
        );
        assert_eq!(field(&game), json!(["two", "seven"]));
        settle(&mut game);
        end_phase(&mut game);
        let state = game.projection(View::Referee).unwrap();
        assert_eq!(state["P1"]["field"], json!([]));
        for id in ["two", "seven"] {
            assert!(
                state["P1"]["cemetery"].as_array().unwrap().contains(&json!(id)),
                "{id} is destroyed by its granted end-phase ability"
            );
        }
    }
}
