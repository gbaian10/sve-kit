use super::look_cost::{Control, fanfare, prepare, select_observed, with_controls};
use super::*;

const CONTROLS: [Control; 4] = [
    ("two", "二費のデレマス", "フォロワー", 2, &["デレマス"]),
    ("three", "三費のデレマス", "フォロワー", 3, &["デレマス"]),
    ("other", "別の仲間", "フォロワー", 1, &[]),
    ("spell", "デレマスの魔法", "スペル", 2, &["デレマス"]),
];

fn prepared() -> &'static SelectedEffects {
    static READY: OnceLock<SelectedEffects> = OnceLock::new();
    READY.get_or_init(|| prepare(&CONTROLS, "3"))
}

fn position(number: &str, candidate: &str) -> Value {
    let mut state = draw_position();
    state["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":number}]);
    state["players"]["P1"]["zones"]["deck"] = json!([
        {"id":"selected","card":candidate,"state":{"cost":8_u8}},
        {"id":"wrong","card":"three","state":{"cost":1_u8}},
        {"id":"other","card":"other"},
        {"id":"tail","card":"two"}
    ]);
    state
}

#[track_caller]
pub(super) fn check_fanfare(
    number: &str,
    seed: &str,
    selected: &SelectedEffects,
    controls: &[Control],
) {
    let mut game = with_controls(selected, controls, &position(number, "two"), seed);
    let question = fanfare(&mut game, number);
    let remainder = select_observed(&mut game, &question, Some("two"));
    order(&mut game, &remainder, 2);
    let view = game.projection(View::Referee).unwrap();
    assert_eq!(
        view["P1"]["field"],
        json!(["source", "selected"]),
        "the real fanfare puts the qualifying follower directly into play"
    );
    assert_eq!(
        view["P1"]["hand"],
        json!([]),
        "the selected card is not added to hand"
    );
    assert_eq!(
        view["P1"]["deck"],
        json!(["tail", "other", "wrong"]),
        "the untouched tail stays above the privately reversed remainder"
    );
    assert_eq!(
        view["P1"]["pp"]["current"], 7_u8,
        "only the real source's printed three PP is paid, not the selected card's changed cost"
    );
    let public = game.projection(View::P2).unwrap();
    let known = public["known_cards"].as_array().unwrap();
    assert!(
        known.iter().any(|card| card["id"] == "selected"),
        "the card put into play becomes public"
    );
    assert!(
        !known.iter().any(|card| ["wrong", "other", "tail"]
            .iter()
            .any(|id| card["id"] == *id)),
        "unselected observed cards and the tail stay private"
    );
    reject_spell(
        with_controls(selected, controls, &position(number, "spell"), seed),
        number,
    );
}

#[track_caller]
fn reject_spell(mut game: Game, number: &str) {
    let question = fanfare(&mut game, number);
    let remainder = select_observed(&mut game, &question, None);
    order(&mut game, &remainder, 3);
    let view = game.projection(View::Referee).unwrap();
    assert_eq!(
        view["P1"]["field"],
        json!(["source"]),
        "a spell with the matching trait never enters the field through the follower-only effect"
    );
    assert_eq!(
        view["P1"]["deck"],
        json!(["tail", "other", "wrong", "selected"]),
        "with no eligible follower all three observed cards are privately reordered at the bottom"
    );
    let public = game.projection(View::P2).unwrap();
    assert!(
        !public["known_cards"]
            .as_array()
            .unwrap()
            .iter()
            .any(|card| ["selected", "wrong", "other", "tail"]
                .iter()
                .any(|id| card["id"] == *id)),
        "unselected observations and the untouched tail remain private"
    );
}

#[test]
fn cp02_093_puts_a_low_original_cost_deresmas_follower_into_play() {
    check_fanfare("CP02-093", "look-cp02", prepared(), &CONTROLS);
}
