use super::*;
const BASE: [&str; 6] = [
    "ECP01-010",
    "ECP01-SL05",
    "ECP01-SP05",
    "ECP01-SSP05",
    "BP22-R18",
    "BP22-SL30",
];
const FORM: [&str; 6] = [
    "ECP01-011",
    "ECP01-SL06",
    "ECP01-SP06",
    "ECP01-SSP06",
    "BP22-R19",
    "BP22-SL31",
];

fn position(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "gentildonna-trigger-permission",
    )
    .unwrap()
}

#[test]
fn gentildonna_all_evolution_printings_damage_other_followers_unless_an_opponent_prohibits_the_occurrence()
 {
    for (base, form) in BASE.into_iter().zip(FORM) {
        for forbidden in [false, true] {
            let mut initial = draw_position();
            initial["players"]["P1"]["zones"]["field"] = json!([
                {"id":"source","card":base},
                {"id":"friend","card":"BP01-040","state":{"hp":10_u8}}
            ]);
            initial["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"form","card":form}]);
            initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":if forbidden {"BP22-R18"} else {"BP01-037"},"state":{"hp":10_u8}}]);
            let mut game = position(&initial);
            let result = game.internal_rule_action(&json!({"do":"evolve","source":"source","evolve_card":"form","pay":{"pp":1_u8}})).unwrap();
            assert_eq!(result.outcome, "resolved");
            meal_race::settle(&mut game);
            let after = game.projection(View::Referee).unwrap();
            assert_eq!(
                after["objects"]["friend"]["hp"],
                if forbidden { 10_u8 } else { 3_u8 }
            );
            assert_eq!(
                after["objects"]["enemy"]["hp"],
                if forbidden { 10_u8 } else { 3_u8 }
            );
            assert!(result.events.iter().any(|event| event["kind"] == "進化"
                && event["object"] == "source"
                && event["with"] == "form"));
            assert_eq!(after["objects"]["source"]["hp"], 7_u8);
            assert_eq!(after["P1"]["pp"]["current"], 9_u8);
        }
    }
}
