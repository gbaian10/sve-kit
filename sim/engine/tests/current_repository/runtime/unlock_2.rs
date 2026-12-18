use super::*;
use sve_engine::game::internal::DecisionView;

fn game_with_rules(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "unlock-2",
    )
    .unwrap()
}

fn awaiting(play: CardPlay) -> DecisionView {
    let CardPlay::Awaiting(question) = play else {
        panic!("expected a printed decision");
    };
    question
}

fn trigger(game: &mut Game) -> CardPlay {
    let question = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &question.domain else {
        panic!("expected a printed trigger");
    };
    assert_eq!(options.len(), 1, "one printed trigger is pending");
    game.answer_internal_card(
        question.actor,
        question.token,
        Answer::Pending(options[0].handle),
    )
    .unwrap()
}

#[test]
fn bp22_035_banishes_only_an_ex_soldier_follower_before_drawing() {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["ex"] = json!([
        {"id":"soldier","card":"BP01-038"},
        {"id":"commander","card":"BP01-037"}
    ]);
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"field-soldier","card":"BP01-038"}]);
    initial["players"]["P1"]["zones"]["deck"] = json!([{"id":"drawn","card":"BP01-037"}]);
    for (number, accepted) in [("BP22-035", false), ("BP22-035", true), ("BP22-P18", true)] {
        initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":number}]);
        let mut game = game_with_rules(&initial);
        let entry = game
            .play_internal_card("source", PlayerId { seat: 1 })
            .unwrap();
        assert!(matches!(entry, CardPlay::Entered(_)));
        let declaration = awaiting(trigger(&mut game));
        assert_eq!(declaration.domain, InputDomain::OptionalCost);
        let payment = game
            .answer_internal_card(
                declaration.actor,
                declaration.token,
                Answer::OptionalCost(accepted),
            )
            .unwrap();
        if !accepted {
            assert_eq!(payment, CardPlay::Cancelled);
            let state = game.projection(View::Referee).unwrap();
            assert_eq!(state["P1"]["ex"], json!(["soldier", "commander"]));
            assert_eq!(state["P1"]["hand"], json!([]));
            continue;
        }
        let materials = awaiting(payment);
        let InputDomain::CostMaterials(domain) = &materials.domain else {
            panic!("expected material payment");
        };
        assert_eq!(domain.members.len(), 1);
        let before = game.projection(View::Referee).unwrap();
        assert_eq!(before["P1"]["ex"], json!(["soldier", "commander"]));
        assert_eq!(before["P1"]["hand"], json!([]));
        game.answer_internal_card(
            PlayerId { seat: 2 },
            materials.token,
            Answer::CostMaterials(vec![domain.members[0].handle]),
        )
        .unwrap_err();
        assert_eq!(game.projection(View::Referee).unwrap(), before);
        resolved(
            game.answer_internal_card(
                materials.actor,
                materials.token,
                Answer::CostMaterials(vec![domain.members[0].handle]),
            )
            .unwrap(),
        );
        let state = game.projection(View::Referee).unwrap();
        assert_eq!(state["P1"]["banish"], json!(["soldier"]));
        assert_eq!(state["P1"]["ex"], json!(["commander"]));
        assert_eq!(state["P1"]["field"], json!(["field-soldier", "source"]));
        assert_eq!(state["P1"]["hand"], json!(["drawn"]));
        assert_eq!(state["P1"]["pp"]["current"], 9_u8);
    }
}
