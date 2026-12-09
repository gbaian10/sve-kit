use super::NumericState;
use crate::EngineFailure;
use crate::catalog::Catalog;
use crate::game::Game;
use crate::game::internal::grant::{GrantOrigin, KeywordProvider, KeywordState};
use crate::ir::{SourceSpan, SpanFields};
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
    NumericState {
        generation,
        attack: 1,
        life: 1,
        effects: Vec::new(),
        pilot: None,
    }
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

    child.internal_numeric_rule_carry("source", generation + 7, generation + 8);
    child
        .internal_grants_rule_carry("source", generation + 7)
        .unwrap();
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
    child.internal_keywords_end_turn(1);
    assert!(!Arc::ptr_eq(
        &child.state.ir_keywords,
        &parent.state.ir_keywords
    ));
    let saved = serde_json::to_value(&child).unwrap();
    assert_eq!(
        saved["state"]["ir_numeric"]["source"]["generation"],
        json!(generation + 1)
    );
    assert_eq!(saved["state"]["ir_keywords"], json!({}));
    assert_eq!(
        serde_json::to_value(&sibling).unwrap(),
        serde_json::to_value(&parent).unwrap()
    );
    let original = serde_json::to_value(&parent).unwrap();
    assert_eq!(
        original["state"]["ir_numeric"]["source"]["generation"],
        json!(generation)
    );
    assert_eq!(
        original["state"]["ir_keywords"]["source"]["generation"],
        json!(generation)
    );
}

#[test]
fn a_save_keeps_the_shared_tables_as_plain_maps() {
    let (parent, _, _, generation) = family();
    let saved = serde_json::to_value(&parent).unwrap();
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
fn play_rollback_restores_effect_tables_and_granted_instances() {
    let (mut parent, _, _, generation) = family();
    let provider = KeywordProvider {
        holder: "source".into(),
        generation,
        card: "unit".into(),
        span: SourceSpan::from(SpanFields {
            card_id: "unit".into(),
            card_no: "unit".into(),
            scope: "ability".into(),
            owner: "unit".into(),
            face: "front".into(),
            field: "effect".into(),
            section: None,
            line: 1,
            fragment: None,
            author_path: "ability".into(),
        }),
        ability: 1,
    };
    let installed = GrantOrigin::Installed {
        provider: provider.clone(),
        execution: 1,
        instruction: 1,
    };
    let continuous = GrantOrigin::Continuous {
        provider,
        effect: 1,
        through: None,
    };
    let kept = parent
        .internal_granted_drain_source("source", &installed)
        .unwrap();
    let mut child = parent.clone();
    let checkpoint = parent.clone();
    assert!(Arc::ptr_eq(
        child.card_runtime.keyword_instances.get(),
        parent.card_runtime.keyword_instances.get()
    ));
    let added = child
        .internal_granted_drain_source("source", &continuous)
        .unwrap();
    assert_eq!(child.runtime_source_printing(added).unwrap(), "unit");
    assert!(matches!(
        parent.runtime_source_printing(added),
        Err(EngineFailure::Invalid(_))
    ));

    let saved = serde_json::to_value(&parent).unwrap();
    child.internal_numeric_rule_carry("source", generation, generation + 1);
    child.internal_keywords_end_turn(1);
    let published = child.published_knowledge();
    child
        .restore_play_origin(checkpoint, published, None)
        .unwrap();
    assert_eq!(serde_json::to_value(&child).unwrap(), saved);
    assert_eq!(child.runtime_source_printing(kept).unwrap(), "unit");
    assert!(matches!(
        child.runtime_source_printing(added),
        Err(EngineFailure::Invalid(_))
    ));
    assert!(Arc::ptr_eq(
        child.card_runtime.keyword_instances.get(),
        parent.card_runtime.keyword_instances.get()
    ));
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
