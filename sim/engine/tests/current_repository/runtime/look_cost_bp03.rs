use super::look_cost::{Control, prepare, select_observed, with_controls};
use super::*;

const CONTROLS: [Control; 4] = [
    ("chess-same", "チェック", "スペル", 1, &["チェス"]),
    ("chess-good", "別のチェスカード", "スペル", 9, &["チェス"]),
    ("other", "別の仲間", "フォロワー", 1, &[]),
    ("enemy", "相手の仲間", "フォロワー", 1, &[]),
];

fn prepared() -> &'static SelectedEffects {
    static READY: OnceLock<SelectedEffects> = OnceLock::new();
    READY.get_or_init(|| prepare(&CONTROLS, "7"))
}

#[track_caller]
fn fixture() -> Game {
    let mut state = draw_position();
    state["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":"BP03-044"}]);
    state["players"]["P1"]["zones"]["deck"] = json!([
        {"id":"same","card":"chess-same"},{"id":"selected","card":"chess-good"},
        {"id":"other","card":"other"},{"id":"tail","card":"chess-good"}
    ]);
    state["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"enemy"}]);
    with_controls(prepared(), &CONTROLS, &state, "look-bp03")
}

#[test]
fn bp03_044_targets_and_damages_before_looking_for_a_differently_named_chess_card() {
    let mut game = fixture();
    let CardPlay::Awaiting(target) = game
        .play_internal_card("source", PlayerId { seat: 1 })
        .unwrap()
    else {
        panic!("formal opposing follower target")
    };
    let InputDomain::Targets(domain) = &target.domain else {
        panic!("formal targets")
    };
    assert_eq!(
        domain.members.len(),
        1_usize,
        "only the opposing follower can be targeted"
    );
    assert!(
        domain.members.iter().all(|member| member.player.seat == 2),
        "the spell targets the opposing field"
    );
    let CardPlay::Awaiting(q) = game
        .answer_internal_card(
            target.actor,
            target.token,
            Answer::Targets(vec![domain.members[0].handle]),
        )
        .unwrap()
    else {
        panic!("private Look after damage")
    };
    assert_eq!(
        game.projection(View::Referee).unwrap()["objects"]["enemy"]["hp"],
        3_u8,
        "the printed four damage happens before the private Look choice"
    );
    let remainder = select_observed(&mut game, &q, Some("chess-good"));
    order(&mut game, &remainder, 2);
    let view = game.projection(View::Referee).unwrap();
    assert_eq!(
        view["P1"]["hand"],
        json!(["selected"]),
        "the chosen differently named Chess card reaches hand"
    );
    assert_eq!(
        view["P1"]["deck"],
        json!(["tail", "other", "same"]),
        "the untouched tail stays on top and the remainder follows the selected bottom order"
    );
    assert_eq!(
        view["P1"]["cemetery"],
        json!(["source"]),
        "the real spell completes and reaches cemetery"
    );
    let opponent = game.projection(View::P2).unwrap();
    let known = opponent["known_cards"].as_array().unwrap();
    assert!(
        known.iter().any(|card| card["id"] == "selected"),
        "only the selected hand card is revealed by the printed instruction"
    );
    assert!(
        !known
            .iter()
            .any(|card| ["same", "other", "tail"].iter().any(|id| card["id"] == *id)),
        "the private remainder and untouched tail stay hidden"
    );
}
