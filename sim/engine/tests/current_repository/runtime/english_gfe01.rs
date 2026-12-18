use super::admission_bp_cp_fixture::{actor, evolve, game, keyword, position};
use super::english_cards::{settle_all, state, take_all};
use super::*;

fn goblins(prefix: &str, count: usize) -> Value {
    json!(
        (0..count)
            .map(|index| json!({"id":format!("{prefix}-{index}"),"card":"BP01-171"}))
            .collect::<Vec<_>>()
    )
}

fn on_field(card: &str) -> Value {
    let mut initial = position(card);
    initial["players"]["P1"]["zones"]["hand"] = json!([]);
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"source","card":card}]);
    initial
}

fn play_all(board: &mut Game, id: &str) {
    let step = board.play_internal_card(id, actor()).unwrap();
    take_all(board, step);
    settle_all(board);
}

#[test]
fn unicorn_warrior_puts_a_unicorn_in_ex_and_grows_a_follower_when_healed() {
    let mut initial = position("GFE01-015EN");
    initial["players"]["P1"]["leader"]["class"] = json!("ビショップ");
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"fort","card":"GFB01a-021EN"}]);
    let mut board = game(&initial);
    play_all(&mut board, "source");
    let stored = state(&board);
    let unicorn = stored["P1"]["ex"][0].as_str().unwrap().to_owned();
    assert_eq!(stored["objects"][&unicorn]["card"], "GFE01-T01EN");
    play_all(&mut board, &unicorn);
    let after = state(&board);
    assert_eq!(
        after["P1"]["leader"]["life"], 23_u8,
        "the Unicorn heals 3: {after}"
    );
    assert_eq!(
        after["objects"]["source"]["power"], 5_u8,
        "one gain this turn"
    );
    assert!(keyword(&after, &unicorn, "守護"));
    // The second gain this turn makes X two.
    let step = board
        .activate_internal_card("fort", activated("GFB01a-021EN"), actor())
        .unwrap();
    take_all(&mut board, step);
    settle_all(&mut board);
    let again = state(&board);
    assert_eq!(again["P1"]["leader"]["life"], 26_u8, "{again}");
    assert_eq!(again["objects"]["source"]["power"], 7_u8, "{again}");
}

#[test]
fn evolved_shining_bellringer_heals_by_hand_size() {
    let mut initial = on_field("GFE01-018EN");
    initial["players"]["P1"]["zones"]["hand"] = goblins("held", 2);
    initial["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"form","card":"GFE01-019EN"}]);
    let mut board = game(&initial);
    evolve(&mut board, "form", 1);
    assert_eq!(state(&board)["P1"]["leader"]["life"], 22_u8);
}

#[test]
fn heavens_gate_lets_each_player_summon_a_follower() {
    let mut initial = position("GFE01-020EN");
    initial["players"]["P1"]["zones"]["deck"] = goblins("deck", 3);
    initial["players"]["P2"]["zones"]["hand"] = json!([{"id":"their","card":"BP01-171"}]);
    let mut board = game(&initial);
    play_all(&mut board, "source");
    let after = state(&board);
    assert_eq!(after["P1"]["field"].as_array().unwrap().len(), 2, "{after}");
    assert_eq!(after["P2"]["field"], json!(["their"]));
    assert_eq!(after["P1"]["deck"], json!([]), "all three cards were drawn");
    assert_eq!(
        after["P1"]["hand"].as_array().unwrap().len(),
        2,
        "three drawn, one summoned"
    );
}
