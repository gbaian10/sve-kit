use super::*;

#[test]
fn bp06_106_and_alias_quick_require_remaining_two_pp_for_heal_and_draw() {
    for (card, pp, zone) in [("BP06-106", 1_u8, "hand"), ("BP06-P30", 2_u8, "ex")] {
        let mut initial = draw_position();
        initial["players"]["P2"]["pp"]["current"] = json!(pp);
        initial["players"]["P2"]["leader"]["life"] = json!(17_u8);
        initial["players"]["P2"]["zones"][zone] = json!([{"id":"concentrate","card":card}]);
        initial["players"]["P2"]["zones"]["deck"] = json!([{"id":"drawn","card":"BP01-037"}]);
        let mut game = game(&initial);
        game.internal_rule_action(&json!({"do":"end-phase"}))
            .unwrap();
        let question = game.internal_quick_choice().unwrap().unwrap();
        let InputDomain::Quick { options, .. } = &question.domain else {
            panic!("Quick");
        };
        assert_eq!(options.len(), 1);
        resolved(
            game.answer_internal_card(
                question.actor,
                question.token,
                Answer::Quick(Some(options[0].handle)),
            )
            .unwrap(),
        );
        let view = game.projection(View::Referee).unwrap();
        assert_eq!(
            view["P2"]["leader"]["life"],
            if pp >= 2 { 18_u8 } else { 17_u8 }
        );
        assert_eq!(
            view["P2"]["hand"],
            if pp >= 2 { json!(["drawn"]) } else { json!([]) }
        );
        assert_eq!(view["P2"]["pp"]["current"], pp);
        assert_eq!(view["P2"]["cemetery"], json!(["concentrate"]));
    }
}
