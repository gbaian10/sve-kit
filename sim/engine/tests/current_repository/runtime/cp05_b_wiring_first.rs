
use super::*;

fn settle(game: &mut Game, mut play: Option<CardPlay>) {
    loop {
        while let Some(CardPlay::Awaiting(question)) = play {
            let answer = match &question.domain {
                InputDomain::Targets(domain) => Answer::Targets(
                    domain.members.iter().take(1).map(|member| member.handle).collect(),
                ),
                InputDomain::CostMaterials(domain) => Answer::CostMaterials(
                    domain.members.iter().map(|member| member.handle).collect(),
                ),
                InputDomain::OptionalCost => Answer::OptionalCost(true),
                InputDomain::WardEntry { .. } => Answer::WardEntry(false),
                _ => panic!("unexpected printed-card choice"),
            };
            play = Some(game.answer_internal_card(question.actor, question.token, answer).unwrap());
        }
        finish_checks(game);
        let Some(question) = game.internal_pending_choice().unwrap() else {
            return;
        };
        let InputDomain::Pending(options) = &question.domain else {
            panic!("pending printed ability");
        };
        play = Some(game.answer_internal_card(question.actor, question.token, Answer::Pending(options[0].handle)).unwrap());
    }
}

fn attack(game: &mut Game, target: &str) {
    assert_eq!(
        game.internal_rule_action(&json!({"do":"attack","attacker":"source","target":target}))
            .unwrap().outcome,
        "resolved",
        "the printed follower can declare this attack",
    );
    settle(game, None);
}

#[test]
fn kou_and_you_move_the_revealed_card_to_the_printed_destination() {
    for (number, destination) in [("CP05-001", "field"), ("BP01-037", "hand")] {
        let mut initial = position_with_source("CP05-016", "field");
        initial["players"]["P1"]["zones"]["deck"] = json!([{"id":"top","card":number}]);
        let mut game = game(&initial);
        attack(&mut game, "P2.leader");
        let board = state(&game);
        assert!(board["P1"][destination].as_array().unwrap().contains(&json!("top")));
        assert_eq!(board["P1"]["deck"], json!([]));
    }
}
