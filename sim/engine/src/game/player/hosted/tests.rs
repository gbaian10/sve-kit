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
fn an_origin_taken_at_its_stop_shares_the_input_worked_out_there() {
    let game = position();
    let stop = InputCache::lazy();
    let asked = stop.read(&game, Viewer::P1);
    let origin = game.into_origin(stop.stop());
    let shared = |cache: &InputCache| Arc::clone(cache.0.as_ref().unwrap().get().unwrap());
    assert!(
        Arc::ptr_eq(&shared(&stop), &shared(&origin.player_inputs)),
        "the origin keeps the stop's input instead of working it out again"
    );
    assert_eq!(origin.input(Viewer::P1), asked);
    assert_eq!(
        origin.input(Viewer::P2),
        origin.compute_player_input(Some(Viewer::P2))
    );
}
