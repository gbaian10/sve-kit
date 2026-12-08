use super::NumericState;
use crate::catalog::Catalog;
use crate::game::Game;
use crate::game::internal::grant::KeywordState;
use alloc::sync::Arc;
use serde_json::{Value, json};

fn game() -> Game {
    let snapshot = json!({"number":"unit","faces":[{"name":"Unit","card_class":"ニュートラル","card_type":"フォロワー","cost":"1","power":"1","hp":"1","traits":[],"text":null,"sections":[]}]}).to_string();
    let registry = json!({"format":1_u8,"kind":"keyword_registry","rule_names":{}}).to_string();
    let document =
        json!({"format":1_u8,"kind":"fixture_cards","cards":{"unit":{"status":"complete"}}})
            .to_string();
    let catalog = Arc::new(
        Catalog::from_fixture_documents(&snapshot, &registry, &[("unit.yaml".into(), document)])
            .unwrap(),
    );
    let position = json!({
        "history":"none",
        "turn":{"active":"P1","first_player":"P1","phase":"main"},
        "players":{"P1":{"zones":{"field":[{"id":"source","card":"unit"}]}}}
    });
    Game::new(
        catalog,
        &position,
        &Value::Null,
        &Value::Null,
        "shared-tables",
    )
    .unwrap()
}

fn numeric(generation: u64) -> NumericState {
    serde_json::from_value(json!({
        "generation": generation, "attack": 1_u8, "life": 1_u8, "effects": [], "pilot": null
    }))
    .unwrap()
}

fn keywords(generation: u64) -> KeywordState {
    serde_json::from_value(json!({"generation": generation, "grants": []})).unwrap()
}

/// A parent and its two branches, all holding one numeric and one keyword state for `source`.
fn family() -> (Game, Game, Game, u64) {
    let mut parent = game();
    let generation = parent.object("source").unwrap().generation;
    Arc::make_mut(&mut parent.state.ir_numeric).insert("source".into(), numeric(generation));
    Arc::make_mut(&mut parent.state.ir_keywords).insert("source".into(), keywords(generation));
    let child = parent.clone();
    let sibling = parent.clone();
    (parent, child, sibling, generation)
}

#[test]
fn a_branch_unshares_a_table_only_when_it_writes_it() {
    let (parent, mut child, sibling, generation) = family();
    assert!(Arc::ptr_eq(
        &child.state.ir_numeric,
        &parent.state.ir_numeric
    ));
    assert!(Arc::ptr_eq(
        &child.state.ir_keywords,
        &parent.state.ir_keywords
    ));

    // A carry from another generation and a removal of an absent holder change nothing.
    child.internal_numeric_rule_carry("source", generation + 7, generation + 8);
    child
        .internal_grants_rule_carry("source", generation + 7)
        .unwrap();
    child.internal_pilot_end_turn(1).unwrap();
    assert!(Arc::ptr_eq(
        &child.state.ir_numeric,
        &parent.state.ir_numeric
    ));
    assert!(Arc::ptr_eq(
        &child.state.ir_keywords,
        &parent.state.ir_keywords
    ));

    child.internal_numeric_rule_carry("source", generation, generation + 1);
    assert!(!Arc::ptr_eq(
        &child.state.ir_numeric,
        &parent.state.ir_numeric
    ));
    assert!(Arc::ptr_eq(
        &child.state.ir_keywords,
        &parent.state.ir_keywords
    ));
    assert_eq!(child.state.ir_numeric["source"].generation, generation + 1);
    for other in [&parent, &sibling] {
        assert_eq!(other.state.ir_numeric["source"].generation, generation);
        assert_eq!(
            serde_json::to_value(&other.state.ir_keywords["source"]).unwrap()["generation"],
            json!(generation)
        );
    }
    assert!(Arc::ptr_eq(
        &sibling.state.ir_numeric,
        &parent.state.ir_numeric
    ));
}

#[test]
fn a_restored_snapshot_and_a_save_keep_the_shared_tables_as_plain_maps() {
    let (parent, mut child, _, generation) = family();
    let snapshot = child.clone();
    child.internal_numeric_rule_carry("source", generation, generation + 1);
    child.internal_keywords_end_turn(1);
    child = snapshot;
    assert!(Arc::ptr_eq(
        &child.state.ir_numeric,
        &parent.state.ir_numeric
    ));
    assert!(Arc::ptr_eq(
        &child.state.ir_keywords,
        &parent.state.ir_keywords
    ));

    let saved = serde_json::to_value(&child).unwrap();
    assert_eq!(
        saved["state"]["ir_numeric"],
        json!({"source": {
            "generation": generation, "attack": 1_u8, "life": 1_u8, "effects": [], "pilot": null
        }})
    );
    assert_eq!(
        saved["state"]["ir_keywords"],
        json!({"source": {"generation": generation, "grants": []}})
    );
    let restored: Game = serde_json::from_value(saved.clone()).unwrap();
    assert_eq!(serde_json::to_value(&restored).unwrap(), saved);
}

#[test]
fn committing_an_empty_state_for_an_absent_holder_keeps_the_table_shared() {
    let parent = game();
    let mut child = parent.clone();
    let generation = child.object("source").unwrap().generation;
    child
        .commit_numeric_state("source", numeric(generation))
        .unwrap();
    assert!(Arc::ptr_eq(
        &child.state.ir_numeric,
        &parent.state.ir_numeric
    ));
    assert!(child.state.ir_numeric.is_empty());
}
