
use super::*;
use sve_engine::game::player::{Input, MainActions, MainIntentKind, QuestionShape};

fn actions(initial: &Value) -> MainActions {
    let mut game = Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "remaining-main-preflight",
    )
    .unwrap();
    game.advance_player_input();
    let Input::Question(question) = game.input(Viewer::P1) else {
        panic!("main action question");
    };
    let QuestionShape::ActionWindow(actions) = question.shape else {
        panic!("main action window");
    };
    actions
}

fn offers_activation(initial: &Value, number: &str, printed_line: u64) -> bool {
    actions(initial).intents.iter().any(|intent| {
        matches!(
            &intent.kind,
            MainIntentKind::Activate { holder, line, .. }
                if holder.properties.card == number && *line == printed_line
        )
    })
}

#[test]
fn bp20_030_field_activation_requires_a_fusion_counter() {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"source","card":"BP20-030"}]);
    assert!(!offers_activation(&initial, "BP20-030", 1));

    initial["players"]["P1"]["zones"]["field"][0]["state"]["counters"] =
        json!({"融合カウンター":1_u8});
    assert!(offers_activation(&initial, "BP20-030", 1));
}

#[test]
fn ecp01_015_meal_requires_a_face_down_carrot() {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"source","card":"ECP01-015"}]);
    assert!(
        !offers_activation(&initial, "ECP01-015", 1),
        "Meal requires a carrot in the evolve deck"
    );

    initial["players"]["P1"]["zones"]["evolve_deck"] = json!([
        {"id":"carrot","card":"CSD01-032","face_up":true}
    ]);
    assert!(
        !offers_activation(&initial, "ECP01-015", 1),
        "a face-up carrot cannot pay for Meal"
    );

    initial["players"]["P1"]["zones"]["evolve_deck"][0]["face_up"] = json!(false);
    assert!(
        offers_activation(&initial, "ECP01-015", 1),
        "a face-down carrot can pay for Meal"
    );
}
