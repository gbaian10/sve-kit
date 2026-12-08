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
fn restoring_a_read_origin_retires_its_old_question() {
    let mut game = position();
    let origin = game.clone().into_origin(StopInputs::default());
    let waiting = origin.input(Viewer::P2);
    assert_eq!(waiting, game.input(Viewer::P2));
    let Input::Question(original) = origin.input(Viewer::P1) else {
        panic!("the origin asks the active seat");
    };
    assert_eq!(Input::Question(original.clone()), game.input(Viewer::P1));

    // The discarded declaration has already published a later input epoch.
    game.state.ir_epoch = original.token.epoch + 1;
    let published = game.published_knowledge();
    game.restore_play_origin(Arc::unwrap_or_clone(origin), published, None)
        .unwrap();
    let Input::Question(restored) = game.input(Viewer::P1) else {
        panic!("the restored position asks the active seat");
    };
    assert_eq!(restored.token.epoch, original.token.epoch + 1);
    assert_eq!(game.input(Viewer::P2), waiting);
}

#[test]
fn main_action_numbering_preserves_both_inputs_of_a_frozen_origin() {
    use crate::game::Numbering;

    let mut game = position();
    let stop = InputCache::lazy();
    let expected = [Viewer::P1, Viewer::P2].map(|viewer| stop.read(&game, viewer));
    assert!(matches!(expected[0], Input::Question(_)));
    assert!(matches!(expected[1], Input::Waiting(_)));

    game.node = game.rule_node("player-rule-");
    game.state.advance(Numbering::Decision);
    let origin = game.into_origin(stop.stop());
    for (viewer, input) in [Viewer::P1, Viewer::P2].into_iter().zip(expected) {
        assert_eq!(origin.input(viewer), input);
        assert_eq!(origin.compute_player_input(Some(viewer)), input);
    }
}
