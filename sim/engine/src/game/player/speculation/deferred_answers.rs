use crate::catalog::Catalog;
use crate::game::Game;
use crate::game::player::Viewer;
use crate::game::replay::Coordinates;
use crate::policy::{Speculation, Standing};
use alloc::sync::Arc;
use serde_json::{Value, json};

/// A supposed game at P1's main action whose answers cannot be listed: the deal recorded a
/// later generation of P1's follower than the board holds.
fn unlistable() -> Game {
    let snapshot = json!({"number":"unit","faces":[{"name":"Unit","card_class":"ニュートラル","card_type":"フォロワー","cost":"1","power":"2","hp":"3","traits":[],"text":null,"sections":[]}]}).to_string();
    let registry = json!({"format":1_u8,"kind":"keyword_registry","rule_names":{}}).to_string();
    let document =
        json!({"format":1_u8,"kind":"fixture_cards","cards":{"unit":{"status":"complete"}}})
            .to_string();
    let catalog = Arc::new(
        Catalog::from_fixture_documents(&snapshot, &registry, &[("unit.yaml".into(), document)])
            .unwrap(),
    );
    let seat = |zones: Value| json!({"leader":{"class":"ニュートラル","life":20_i32},"pp":{"current":2_i32,"max":2_i32},"ep":0_i32,"sep":0_i32,"construction":"class","zones":zones});
    let position = json!({
        "history":"explicit",
        "turn":{"active":"P1","first_player":"P1","phase":"main","elapsed_turns":{"P1":3_i32,"P2":2_i32}},
        "players":{
            "P1":seat(json!({"deck":[],"field":[{"id":"source","card":"unit"}]})),
            "P2":seat(json!({"deck":[]}))
        }
    });
    let mut game = Game::new(catalog, &position, &Value::Null, &Value::Null, "unlistable").unwrap();
    game.state.objects.get_mut("source").unwrap().generation = 1;
    game.replay = Coordinates::for_deal(&game);
    game.state.objects.get_mut("source").unwrap().generation = 0;
    game.player_epoch = game.player_epoch.saturating_add(1);
    game
}

#[test]
fn a_failure_found_only_by_listing_answers_surfaces_where_they_are_asked() {
    let supposed = Speculation::new(unlistable(), Viewer::P1);
    assert!(supposed.observation().is_some());
    assert_eq!(supposed.candidates(4).unwrap().choices, []);
    assert_eq!(supposed.standing(), Standing::Fault);
    // Once listing has failed, the fault is known and the board is withheld.
    assert_eq!(supposed.observation(), None);
}
