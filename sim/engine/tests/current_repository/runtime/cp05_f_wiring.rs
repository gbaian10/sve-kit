use super::ability_combinations::{
    evolve, evolve_position, loaded, play, position, view,
};
use super::*;

fn support(card: &str, zone: &str) -> Value {
    let mut initial = position(card, zone);
    initial["players"]["P1"]["leader"]["life"] = json!(10_u8);
    initial["players"]["P1"]["zones"]["deck"] = json!([
        {"id":"top","card":"CP05-110"},
        {"id":"second","card":"CP05-099"},
        {"id":"third","card":"BP01-171"},
        {"id":"fourth","card":"BP01-171"}
    ]);
    initial["players"]["P2"]["zones"]["deck"] = json!([{"id":"reply","card":"BP01-171"}]);
    initial
}

fn token_card(game: &Game, index: usize) -> Value {
    let state = view(game);
    let id = state["P1"]["ex"][index].as_str().unwrap();
    state["objects"][id]["card"].clone()
}

#[test]
fn luminiera_reveals_the_top_light_card_and_only_increases_maximum_pp() {
    let mut initial = support("CP05-096", "hand");
    initial["players"]["P1"]["pp"] = json!({"current":3_u8,"max":5_u8});
    let mut game = loaded(&initial);
    play(&mut game, &[]);
    let state = view(&game);
    assert_eq!(state["P1"]["pp"], json!({"current":0_u8,"max":6_u8}));
    assert_eq!(state["P1"]["deck"][0], "top");
}

fn place_cost_five(initial: &mut Value) {
    initial["players"]["P1"]["zones"]["field"] = json!([
        {"id":"support","card":"CP05-105"}
    ]);
}

#[test]
fn tikoh_entry_heals_with_a_cost_five_granblue_follower() {
    let mut initial = support("CP05-097", "hand");
    place_cost_five(&mut initial);
    let mut game = loaded(&initial);
    play(&mut game, &[]);
    assert_eq!(view(&game)["P1"]["leader"]["life"], 12_u8);
    assert_eq!(token_card(&game, 0), "CP05-T13");
}

#[test]
fn lyria_keeps_one_granblue_card_and_orders_the_others_below_an_unseen_card() {
    let mut game = loaded(&support("CP05-110", "hand"));
    play(&mut game, &[]);
    let state = view(&game);
    assert_eq!(state["P1"]["hand"], json!(["top"]));
    assert_eq!(state["P1"]["deck"], json!(["fourth", "second", "third"]));
}

#[test]
fn tikoh_evolution_heals_two_with_a_cost_five_granblue_follower() {
    let mut initial = evolve_position("CP05-097", "CP05-098");
    initial["players"]["P1"]["leader"]["life"] = json!(10_u8);
    initial["players"]["P1"]["zones"]["field"] = json!([
        {"id":"source","card":"CP05-097"},
        {"id":"support","card":"CP05-105"}
    ]);
    let mut game = loaded(&initial);
    evolve(&mut game, 1);
    assert_eq!(view(&game)["P1"]["leader"]["life"], 12_u8);
}
