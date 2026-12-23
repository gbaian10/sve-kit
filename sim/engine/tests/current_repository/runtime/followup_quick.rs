use super::followup_materials::{board, declare};
use super::*;
use sve_engine::game::internal::DamageShare;

fn evolve_without_departures(game: &mut Game) {
    assert_eq!(
        game.internal_rule_action(
            &json!({"do":"evolve","source":"source","evolve_card":"form","pay":{"pp":2_u8}})
        )
        .unwrap()
        .outcome,
        "resolved",
        "the actual linked evolution pays its printed fee"
    );
    finish_checks(game);
    let mut play = declare(game, 2);
    while let CardPlay::Awaiting(q) = play {
        let answer = match &q.domain {
            InputDomain::Targets(domain) => {
                assert_eq!(
                    domain.members.len(),
                    1,
                    "only the surviving boss can receive the evolution damage"
                );
                Answer::Targets(vec![domain.members[0].handle])
            }
            InputDomain::Distribution(domain) => {
                assert_eq!(
                    domain.total,
                    Nat(5),
                    "the printed evolved ability distributes exactly five damage"
                );
                Answer::Distribution(vec![DamageShare {
                    handle: domain.members[0].handle,
                    amount: Nat(5),
                }])
            }
            _ => panic!("one surviving evolution recipient"),
        };
        play = game.answer_internal_card(q.actor, q.token, answer).unwrap();
    }
    resolved(play);
    finish_checks(game);
    assert!(
        game.internal_pending_choice().unwrap().is_none(),
        "five damage does not kill the twenty-health target"
    );
}

fn act_twice(game: &mut Game, printing: &str) {
    let ability = followup_materials::prepared().current[printing]
        .program
        .card()
        .abilities
        .iter()
        .find(|ability| ability.source.line == 3)
        .unwrap()
        .node
        .id;
    for count in [4_usize, 2] {
        let CardPlay::Awaiting(q) = game
            .activate_internal_card("source", ability, PlayerId { seat: 1 })
            .unwrap()
        else {
            panic!("two Viper fee")
        };
        let InputDomain::CostMaterials(domain) = &q.domain else {
            panic!("Viper cost materials")
        };
        assert_eq!(
            domain.members.len(),
            count,
            "only the remaining own Vipers can pay the next activation"
        );
        resolved(
            game.answer_internal_card(q.actor, q.token, Answer::CostMaterials(vec![0, 1]))
                .unwrap(),
        );
        finish_checks(game);
    }
}

#[test]
fn sweet_medusa_q1073_stacks_two_activations_on_one_next_card_without_discounting_the_second() {
    for printing in ["BP08-036", "BP08-SL08"] {
        let mut initial = draw_position();
        initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"first-card","card":"followup-large"},{"id":"second-card","card":"followup-large"}]);
        let mut field = vec![json!({"id":"source","card":"BP08-035","state":{"acted":false}})];
        field.extend((0..4_u8).map(|n| json!({"id":format!("viper{n}"),"card":"BP04-T01"})));
        initial["players"]["P1"]["zones"]["field"] = json!(field);
        initial["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"form","card":printing}]);
        initial["players"]["P2"]["zones"]["field"] =
            json!([{"id":"boss","card":"followup-neutral"}]);
        let mut game = board(&initial);
        evolve_without_departures(&mut game);
        act_twice(&mut game, printing);
        assert_eq!(
            game.projection(View::Referee).unwrap()["P1"]["pp"]["current"],
            8_u8,
            "neither activation spends PP or consumes the other installation"
        );
        assert!(matches!(
            game.play_internal_card("first-card", PlayerId { seat: 1 })
                .unwrap(),
            CardPlay::Entered(_)
        ));
        finish_checks(&mut game);
        assert_eq!(
            game.projection(View::Referee).unwrap()["P1"]["pp"]["current"],
            6_u8,
            "printed six is reduced by both independent installations to two"
        );
        assert!(matches!(
            game.play_internal_card("second-card", PlayerId { seat: 1 })
                .unwrap(),
            CardPlay::Entered(_)
        ));
        finish_checks(&mut game);
        assert_eq!(
            game.projection(View::Referee).unwrap()["P1"]["pp"]["current"],
            0_u8,
            "both reductions were consumed by the first card"
        );
    }
}
