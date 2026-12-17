//! Whole-card runtime guards for synthetic lowering fixtures.

use super::*;
use sve_engine::EngineFailure;

#[test]
fn unknown_printed_cost_rejects_even_an_empty_card_but_zero_is_known() {
    let initial = setup(1, json!([]));
    let mut game = Game::new(
        catalog_with_cost(&Value::Null),
        &initial,
        &Value::Null,
        &Value::Null,
        "missing-cost",
    )
    .unwrap();
    let before = exact_authority(&game);
    assert!(
        matches!(game.load_internal_card("unit-follower", &card(vec![])), Err(EngineFailure::Unsupported(reason)) if reason.contains("missing printed card cost"))
    );
    assert_eq!(exact_authority(&game), before);
    let mut dash = Game::new(
        catalog_with_cost(&json!("-")),
        &initial,
        &Value::Null,
        &Value::Null,
        "dash-cost",
    )
    .unwrap();
    assert!(matches!(
        dash.load_internal_card("unit-follower", &card(vec![])),
        Err(EngineFailure::Unsupported(_))
    ));
    let mut zero = Game::new(
        catalog_with_cost(&json!("0")),
        &initial,
        &Value::Null,
        &Value::Null,
        "zero-cost",
    )
    .unwrap();
    zero.load_internal_card("unit-follower", &card(vec![]))
        .unwrap();
}
