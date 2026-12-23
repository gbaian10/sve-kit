use super::look_cost::{Control, fanfare, order_rest, prepare, select_observed, with_controls};
use super::*;
use sve_engine::game::internal::DecisionView;

const CONTROLS: [Control; 5] = [
    ("one", "一費の仲間", "フォロワー", 1, &[]),
    ("three", "三費の仲間", "フォロワー", 3, &[]),
    ("four", "四費の仲間", "フォロワー", 4, &[]),
    ("spell", "一費の魔法", "スペル", 1, &[]),
    ("amulet", "一費の護符", "アミュレット", 1, &[]),
];

fn prepared() -> &'static SelectedEffects {
    static READY: OnceLock<SelectedEffects> = OnceLock::new();
    READY.get_or_init(|| prepare(&CONTROLS, "3"))
}

#[track_caller]
fn fixture(deck: &[(&str, &str, u8)], legal_enemy: bool) -> Game {
    let mut state = draw_position();
    state["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":"BP05-109"}]);
    state["players"]["P1"]["zones"]["deck"] = json!(
        deck.iter()
            .map(|(id, card, cost)| json!({"id":id,"card":card,"state":{"cost":cost}}))
            .collect::<Vec<_>>()
    );
    state["players"]["P2"]["zones"]["field"] = json!([
        {"id":"enemy-good","card":"one","state":{"cost":8_u8}},
        {"id":"enemy-wrong","card":"four","state":{"cost":1_u8}}
    ]);
    if !legal_enemy {
        state["players"]["P2"]["zones"]["field"] =
            json!([{ "id":"enemy-wrong", "card":"four", "state":{"cost":1_u8}}]);
    }
    with_controls(prepared(), &CONTROLS, &state, "look-bp05")
}

fn modes(game: &mut Game) -> DecisionView {
    let question = fanfare(game, "BP05-109");
    let InputDomain::Modes { modes: choices, .. } = &question.domain else {
        panic!("Fina offers its printed modes")
    };
    assert_eq!(
        choices.clone(),
        vec![ModeId(1), ModeId(2)],
        "both modes are legal while an original one-cost opposing follower exists"
    );
    question
}

#[test]
fn bp05_109_chooses_private_original_cost_look_or_a_formal_destruction_target() {
    let mut game = fixture(
        &[
            ("selected", "one", 8),
            ("wrong", "four", 1),
            ("spell", "spell", 1),
            ("amulet", "amulet", 1),
            ("extra", "three", 1),
            ("tail", "one", 1),
        ],
        true,
    );
    let choice = modes(&mut game);
    let question = awaiting(
        game.answer_internal_card(choice.actor, choice.token, Answer::Modes(vec![ModeId(1)]))
            .unwrap(),
    );
    let order = select_observed(&mut game, &question, Some("one"));
    order_rest(
        &mut game,
        &order,
        &["tail", "extra", "amulet", "spell", "wrong"],
    );
    let view = game.projection(View::Referee).unwrap();
    assert_eq!(
        view["P1"]["hand"],
        json!(["selected"]),
        "the chosen original one-cost follower is added to hand"
    );
    assert_eq!(
        view["P2"]["field"],
        json!(["enemy-good", "enemy-wrong"]),
        "the Look mode does not destroy a follower"
    );
    let public = game.projection(View::P2).unwrap();
    let known = public["known_cards"].as_array().unwrap();
    assert!(
        known.iter().any(|card| card["id"] == "selected"),
        "the selected hand card is publicly revealed"
    );
    assert!(
        !known
            .iter()
            .any(|card| ["wrong", "spell", "amulet", "extra", "tail"]
                .iter()
                .any(|id| card["id"] == *id)),
        "unselected observed cards and the tail remain private"
    );
    check_destroy_mode();
    check_unavailable_destroy_mode();
}

fn check_destroy_mode() {
    let mut game = fixture(&[("tail", "one", 1)], true);
    let choice = modes(&mut game);
    let question = awaiting(
        game.answer_internal_card(choice.actor, choice.token, Answer::Modes(vec![ModeId(2)]))
            .unwrap(),
    );
    let InputDomain::Targets(domain) = &question.domain else {
        panic!("the destroy mode declares a formal target")
    };
    assert_eq!(
        domain.members.len(),
        1_usize,
        "only the opposing original one-cost follower is a legal target"
    );
    assert_eq!(
        domain.members[0].card.as_deref(),
        Some("one"),
        "changed current costs do not change the formal original-cost restriction"
    );
    resolved(
        game.answer_internal_card(
            question.actor,
            question.token,
            Answer::Targets(vec![domain.members[0].handle]),
        )
        .unwrap(),
    );
    let view = game.projection(View::Referee).unwrap();
    assert_eq!(
        view["P2"]["field"],
        json!(["enemy-wrong"]),
        "the legal opposing follower is destroyed"
    );
    assert_eq!(
        view["P2"]["cemetery"],
        json!(["enemy-good"]),
        "the destroyed target reaches cemetery"
    );
    assert_eq!(
        view["P1"]["deck"],
        json!(["tail"]),
        "the destroy mode never observes or moves deck cards"
    );
}

fn check_unavailable_destroy_mode() {
    let mut game = fixture(&[("tail", "one", 1)], false);
    let question = fanfare(&mut game, "BP05-109");
    let InputDomain::Modes { modes: choices, .. } = &question.domain else {
        panic!("choice legality is checked before selection")
    };
    assert_eq!(
        choices.clone(),
        vec![ModeId(1)],
        "Q879 forbids choosing destroy without a legal formal target"
    );
}
