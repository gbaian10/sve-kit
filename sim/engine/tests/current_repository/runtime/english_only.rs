use super::*;

#[test]
fn spectral_cascade_buries_five_then_draws_in_an_opponents_end_phase() {
    let mut initial = draw_position();
    initial["players"]["P2"]["zones"]["hand"] = json!([{"id":"cascade","card":"GFB01c-022EN"}]);
    let deck = ["one", "two", "three", "four", "five", "drawn"]
        .map(|id| json!({"id":id,"card":"BP01-037"}));
    initial["players"]["P2"]["zones"]["deck"] = json!(deck);
    let mut game = game(&initial);
    game.internal_rule_action(&json!({"do":"end-phase"}))
        .unwrap();
    let quick = game.internal_quick_choice().unwrap().unwrap();
    let InputDomain::Quick { options, .. } = &quick.domain else {
        panic!("end-of-turn Quick window");
    };
    assert_eq!(quick.actor, PlayerId { seat: 2 });
    assert_eq!(options.len(), 1);
    assert_eq!(options[0].card, "GFB01c-022EN");
    resolved(
        game.answer_internal_card(
            quick.actor,
            quick.token,
            Answer::Quick(Some(options[0].handle)),
        )
        .unwrap(),
    );
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(
        state["P2"]["cemetery"],
        json!(["one", "two", "three", "four", "five", "cascade"])
    );
    assert_eq!(state["P2"]["hand"], json!(["drawn"]));
}
