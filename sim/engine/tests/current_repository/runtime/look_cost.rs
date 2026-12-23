use super::*;
use sve_engine::game::internal::DecisionView;

pub(super) type Control = (
    &'static str,
    &'static str,
    &'static str,
    u8,
    &'static [&'static str],
);

#[track_caller]
pub(super) fn prepare(controls: &[Control], hp: &str) -> SelectedEffects {
    let (mut snapshot, keywords, mut input) = inputs().clone();
    for &(number, name, kind, cost, traits) in controls {
        let follower = kind == "フォロワー";
        append(
            &mut snapshot,
            &mut input,
            number,
            &json!({
                "name":name,"card_class":"ニュートラル","card_type":kind,
                "traits":traits,
                "cost":cost.to_string(),"power":if follower {"1"} else {"-"},
                "hp":if follower {hp} else {"-"},"text":null,"sections":[]
            }),
        );
    }
    repository::selection_with_rules_from(&snapshot, &keywords, &input)
}

#[track_caller]
pub(super) fn with_controls(
    selected: &SelectedEffects,
    controls: &[Control],
    initial: &Value,
    seed: &str,
) -> Game {
    let mut game =
        Game::from_selected_effects(selected.clone(), initial, &Value::Null, &Value::Null, seed)
            .unwrap();
    let empty = WellFormedCardProgram::check(CardProgram {
        abilities: vec![],
        card_play_costs: vec![],
    })
    .unwrap();
    for (control, ..) in controls {
        game.load_internal_card(control, &empty).unwrap();
    }
    game
}

#[track_caller]
pub(super) fn fanfare(game: &mut Game, number: &str) -> DecisionView {
    assert!(
        matches!(
            game.play_internal_card("source", PlayerId { seat: 1 })
                .unwrap(),
            CardPlay::Entered(_)
        ),
        "{number} enters the field"
    );
    let pending = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &pending.domain else {
        panic!("printed trigger")
    };
    let handle = options.iter().find(|o| o.card == number).unwrap().handle;
    expect_decision(
        "expected a printed choice",
        game.answer_internal_card(pending.actor, pending.token, Answer::Pending(handle))
            .unwrap(),
    )
}

#[track_caller]
pub(super) fn select_observed(
    game: &mut Game,
    q: &DecisionView,
    expected: Option<&str>,
) -> DecisionView {
    let InputDomain::Targets(domain) = &q.domain else {
        panic!("private observed choice")
    };
    assert_eq!(
        domain.cardinality.minimum,
        Nat(0),
        "taking a card is optional"
    );
    assert_eq!(
        domain.cardinality.maximum,
        Some(Nat(1)),
        "at most one observed card may enter play"
    );
    assert_eq!(
        domain.members.len(),
        usize::from(expected.is_some()),
        "the filter must exclude the unobserved tail and every ineligible card"
    );
    assert_eq!(
        domain
            .members
            .first()
            .and_then(|member| member.card.as_deref()),
        expected,
        "only the expected observed card qualifies"
    );
    let handles = domain.members.iter().map(|member| member.handle).collect();
    assert!(
        game.internal_decision(View::P2).is_none(),
        "only the observer receives the private question"
    );
    expect_decision(
        "expected a remainder order",
        game.answer_internal_card(q.actor, q.token, Answer::Targets(handles))
            .unwrap(),
    )
}

#[track_caller]
pub(super) fn order_rest(game: &mut Game, question: &DecisionView, deck: &[&str]) {
    order(game, question, deck.len().checked_sub(1).unwrap());
    assert_eq!(
        game.projection(View::Referee).unwrap()["P1"]["deck"],
        json!(deck),
        "the reversed remainder stays below the untouched tail"
    );
}

const CONTROLS: [Control; 5] = [
    ("f-one", "一費の仲間", "フォロワー", 1, &[]),
    ("f-two", "二費の仲間", "フォロワー", 2, &[]),
    ("s-one", "一費の魔法", "スペル", 1, &[]),
    ("a-two", "二費の護符", "アミュレット", 2, &[]),
    ("other-f", "別の仲間", "フォロワー", 3, &[]),
];

fn prepared() -> &'static SelectedEffects {
    static READY: OnceLock<SelectedEffects> = OnceLock::new();
    READY.get_or_init(|| prepare(&CONTROLS, "3"))
}

#[track_caller]
fn fixture(deck: &[(&str, &str, u8)]) -> Game {
    let mut state = draw_position();
    state["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":"BP01-039"}]);
    state["players"]["P1"]["zones"]["deck"] = json!(
        deck.iter()
            .map(|(id, card, cost)| json!({"id":id,"card":card,"state":{"cost":cost}}))
            .collect::<Vec<_>>()
    );
    state["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"f-one"}]);
    with_controls(prepared(), &CONTROLS, &state, "look-cost")
}

#[test]
fn bp01_039_uses_effective_cost_to_field_and_preserves_private_receipt_authority() {
    let mut game = fixture(&[
        ("wrong", "f-one", 2),
        ("selected", "f-two", 1),
        ("spell", "s-one", 1),
        ("amulet", "a-two", 2),
        ("other", "other-f", 3),
        ("tail", "f-two", 1),
    ]);
    let q = fanfare(&mut game, "BP01-039");
    let before = game.projection(View::Referee).unwrap();
    assert!(
        game.answer_internal_card(PlayerId { seat: 2 }, q.token, Answer::Targets(vec![0]))
            .is_err(),
        "the opponent cannot answer a private Look"
    );
    assert!(
        game.answer_internal_card(q.actor, q.token, Answer::Targets(vec![999]))
            .is_err(),
        "a foreign handle cannot select an unobserved deck card"
    );
    assert_eq!(
        game.projection(View::Referee).unwrap(),
        before,
        "rejected choices preserve the position"
    );
    let order = select_observed(&mut game, &q, Some("f-two"));
    let waiting = game.projection(View::Referee).unwrap();
    assert!(
        game.answer_internal_card(q.actor, q.token, Answer::Targets(vec![0]))
            .is_err(),
        "the consumed target token cannot answer the remainder order"
    );
    assert_eq!(
        game.projection(View::Referee).unwrap(),
        waiting,
        "a stale answer preserves the order question and position"
    );
    order_rest(
        &mut game,
        &order,
        &["tail", "other", "amulet", "spell", "wrong"],
    );
    assert_eq!(
        game.projection(View::Referee).unwrap()["P1"]["field"],
        json!(["source", "selected"]),
        "the effective one-cost follower enters the field directly"
    );
}
