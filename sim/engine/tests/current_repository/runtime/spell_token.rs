use super::*;

#[test]
fn bp07_t02_spell_token_uses_authority_quick_window_and_intrinsic_cost() {
    let mut initial = draw_position();
    initial["players"]["P2"]["leader"]["life"] = json!(17_u8);
    initial["players"]["P2"]["zones"]["ex"] = json!([{"id":"repair","card":"BP07-T02"}]);
    let mut game = game(&initial);
    game.internal_rule_action(&json!({"do":"end-phase"}))
        .unwrap();
    let question = game.internal_quick_choice().unwrap().unwrap();
    let InputDomain::Quick { options, .. } = &question.domain else {
        panic!("Quick window");
    };
    assert_eq!(options.len(), 1);
    assert_eq!(options[0].card, "BP07-T02");
    assert_eq!(options[0].zone, "ex");
    resolved(
        game.answer_internal_card(
            question.actor,
            question.token,
            Answer::Quick(Some(options[0].handle)),
        )
        .unwrap(),
    );
    let view = game.projection(View::Referee).unwrap();
    assert_eq!(view["P2"]["leader"]["life"], 18_u8);
    assert_eq!(view["P2"]["pp"]["current"], 9_u8);
    assert_eq!(view["P2"]["ex"], json!([]));
    assert_eq!(view["P2"]["cemetery"], json!([]));
    assert!(view["objects"]["repair"].is_null());
    game.resume_internal_card().unwrap();
    let next = game.internal_quick_choice().unwrap().unwrap();
    assert!(matches!(&next.domain, InputDomain::Quick { options: left, .. } if left.is_empty()));
}
