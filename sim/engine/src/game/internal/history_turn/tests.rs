use super::*;
use crate::catalog::Catalog;
use crate::game::{Object, ObjectState};
use alloc::sync::Arc;
use core::ptr;
use serde_json::{Value, json};

fn names(values: &[&str]) -> Vec<String> {
    values.iter().map(|&name| name.to_owned()).collect()
}

#[test]
fn holder_name_exclusion_matches_any_saved_name_and_rejects_unknown_names() {
    let holder = names(&["サルビアパンサー", "alias"]);
    assert!(
        shares_holder_name(Some(&names(&["サルビアパンサー"])), &holder).unwrap(),
        "the same printed name is excluded"
    );
    assert!(
        shares_holder_name(Some(&names(&["ガザニアフォックス", "alias"])), &holder).unwrap(),
        "one shared alias is enough to exclude"
    );
    assert!(
        !shares_holder_name(Some(&names(&["ガザニアフォックス"])), &holder).unwrap(),
        "disjoint names count"
    );
    assert!(
        shares_holder_name(None, &holder).is_err(),
        "a subject without saved names is never treated as differently named"
    );
}

fn reset_board(states: &[Value]) -> Game {
    let snapshot = json!({"number":"unit","faces":[{"name":"unit","card_class":"ニュートラル","card_type":"フォロワー","cost":"1","power":"1","hp":"1","traits":[],"text":null,"sections":[]}]}).to_string();
    let registry = json!({"format":1_u8,"kind":"keyword_registry","rule_names":{}}).to_string();
    let document =
        json!({"format":1_u8,"kind":"fixture_cards","cards":{"unit":{"status":"complete"}}})
            .to_string();
    let catalog = Arc::new(
        Catalog::from_fixture_documents(&snapshot, &registry, &[("unit.yaml".into(), document)])
            .unwrap(),
    );
    let initial = json!({"history":"explicit","turn":{"active":"P1","first_player":"P1","phase":"main","elapsed_turns":{"P1":1_u8,"P2":1_u8}},"players":{"P1":{"leader":{"class":"ニュートラル","life":20_u8},"pp":{"current":1_u8,"max":1_u8},"ep":0_u8,"sep":0_u8,"zones":{}},"P2":{"leader":{"class":"ニュートラル","life":20_u8},"pp":{"current":1_u8,"max":1_u8},"ep":0_u8,"sep":0_u8,"zones":{}}}});
    let mut game = Game::new(
        catalog,
        &initial,
        &Value::Null,
        &Value::Null,
        "turn-mark-reset",
    )
    .unwrap();
    for (index, state) in states.iter().enumerate() {
        assert!(game.state.objects.insert(Object {
            id: format!("legacy-{index:02}"),
            card: "unit".into(),
            printing_slot: None,
            owner: "P1".into(),
            controller: "P1".into(),
            zone: "field".into(),
            generation: 0,
            state: ObjectState::from_legacy(state.clone()),
            copied_characteristics: None,
        }));
    }
    game
}

#[test]
fn turn_mark_reset_normalizes_legacy_marks_and_leaves_reset_objects_shared() {
    let cases = [
        (
            json!({"stats_increased_this_turn":false}),
            json!({"stats_increased_this_turn":false}),
        ),
        (
            json!({"stats_increased_this_turn":true}),
            json!({"stats_increased_this_turn":false}),
        ),
        (json!({}), json!({"stats_increased_this_turn":false})),
        (
            json!({"stats_increased_this_turn":null}),
            json!({"stats_increased_this_turn":false}),
        ),
        (
            json!({"stats_increased_this_turn":false,"damaged_this_turn":false}),
            json!({"stats_increased_this_turn":false}),
        ),
        (
            json!({"stats_increased_this_turn":false,"control_changed_this_turn":null}),
            json!({"stats_increased_this_turn":false}),
        ),
        (
            json!({"stats_increased_this_turn":false,"attacks_this_turn":0_i64}),
            json!({"stats_increased_this_turn":false,"attacks_this_turn":0_i64}),
        ),
        (
            json!({"stats_increased_this_turn":false,"attacks_this_turn":2_i64}),
            json!({"stats_increased_this_turn":false,"attacks_this_turn":0_i64}),
        ),
        (
            json!({"stats_increased_this_turn":false,"attacks_this_turn":null}),
            json!({"stats_increased_this_turn":false,"attacks_this_turn":0_i64}),
        ),
        (
            json!({"stats_increased_this_turn":false,"entered_this_turn":true,"acted":true}),
            json!({"stats_increased_this_turn":false,"entered_this_turn":true,"acted":true}),
        ),
        (Value::Null, json!({"stats_increased_this_turn":false})),
    ];
    let inputs = cases
        .iter()
        .map(|(input, _)| input.clone())
        .collect::<Vec<_>>();
    let mut game = reset_board(&inputs);
    game.internal_reset_object_turn_marks();
    for (index, (_, expected)) in cases.iter().enumerate() {
        let object = game
            .state
            .objects
            .get(&format!("legacy-{index:02}"))
            .unwrap();
        assert_eq!(
            &serde_json::to_value(&object.state).unwrap(),
            expected,
            "case {index}"
        );
    }

    // A reset that changes nothing must not copy shared object pages.
    let parent = game.clone();
    game.internal_reset_object_turn_marks();
    for (id, object) in parent.state.objects.iter() {
        assert!(
            ptr::eq(object, game.state.objects.get(id).unwrap()),
            "{id} was copied by a reset that changed nothing"
        );
    }
}
