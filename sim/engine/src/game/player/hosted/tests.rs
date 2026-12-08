use super::*;
use crate::catalog::Catalog;
use serde_json::{Value, json};

fn position() -> Game {
    let snapshot = json!({"number":"unit","faces":[{"name":"unit","card_class":"ニュートラル","card_type":"フォロワー","cost":"1","power":"2","hp":"3","traits":[],"text":null,"sections":[]}]}).to_string();
    let registry = json!({"format":1_u8,"kind":"keyword_registry","rule_names":{}}).to_string();
    let document =
        json!({"format":1_u8,"kind":"fixture_cards","cards":{"unit":{"status":"complete"}}})
            .to_string();
    let catalog = Arc::new(
        Catalog::from_fixture_documents(&snapshot, &registry, &[("unit.yaml".into(), document)])
            .unwrap(),
    );
    let initial = json!({"history":"explicit","turn":{"active":"P1","first_player":"P1","phase":"main","elapsed_turns":{"P1":3_u8,"P2":2_u8}},"players":{
        "P1":{"leader":{"class":"ニュートラル","life":20_u8},"pp":{"current":2_u8,"max":2_u8},"ep":0_u8,"sep":0_u8,"zones":{"hand":[{"id":"h","card":"unit"}]}},
        "P2":{"leader":{"class":"ニュートラル","life":20_u8},"pp":{"current":2_u8,"max":2_u8},"ep":0_u8,"sep":0_u8,"zones":{"field":[{"id":"s","card":"unit"}]}}
    }});
    let mut game = Game::new(
        catalog,
        &initial,
        &Value::Null,
        &Value::Null,
        "origin-inputs",
    )
    .unwrap();
    game.advance_player_input();
    game
}

#[test]
fn a_frozen_origin_works_out_its_input_once_and_a_restored_one_reads_live() {
    let mut game = position();
    let origin = game.clone().into_origin();
    for viewer in [Viewer::P1, Viewer::P2] {
        assert_eq!(
            origin.input(viewer),
            origin.compute_player_input(Some(viewer)),
            "the shared input is the one each read would work out"
        );
    }
    assert!(
        matches!(origin.input(Viewer::P1), Input::Question(_)),
        "the fixture asks the active seat"
    );
    assert!(
        origin.player_inputs.0.as_ref().unwrap().get().is_some(),
        "the origin keeps what it worked out"
    );
    let published = game.published_knowledge();
    game.restore_play_origin(Arc::unwrap_or_clone(origin), published, None)
        .unwrap();
    assert!(
        !game.player_inputs.enabled(),
        "a restored position moves on, so it reads its input live again"
    );
}
