use super::*;
use sve_engine::game::internal::{DecisionView, SearchAnswer};

/// Synthetic materials isolate the admitted programs from unrelated card abilities.
const STAND_INS: [(&str, &str, &str, &[&str], u8); 10] = [
    (
        "pay-unit",
        "test unit",
        "フォロワー",
        &["ウマ娘", "自然", "アイドル"],
        1,
    ),
    (
        "pay-royal",
        "pay-royal",
        "フォロワー",
        &["ロイヤルパラディン"],
        1,
    ),
    (
        "pay-shadow",
        "pay-shadow",
        "フォロワー",
        &["シャドウパラディン"],
        1,
    ),
    ("pay-pale", "pay-pale", "フォロワー", &["ペイルムーン"], 1),
    ("pay-kagero", "pay-kagero", "フォロワー", &["かげろう"], 1),
    ("pay-aqua", "pay-aqua", "フォロワー", &["アクアフォース"], 1),
    (
        "pay-oracle",
        "pay-oracle",
        "フォロワー",
        &["オラクルシンクタンク"],
        1,
    ),
    ("pay-amulet", "test amulet", "アミュレット", &[], 5),
    ("pay-lara-a", "ララミアA", "フォロワー", &[], 1),
    ("pay-lara-b", "ララミアB", "フォロワー", &[], 1),
];

fn prepared() -> &'static SelectedEffects {
    static SELECTED: OnceLock<SelectedEffects> = OnceLock::new();
    SELECTED.get_or_init(|| {
        let (mut snapshot, keywords, mut input) = producer_inputs();
        for (id, name, kind, traits, cost) in STAND_INS {
            snapshot.push_str(&json!({"number":id,"faces":[{"name":name,"card_class":"ニュートラル","card_type":kind,"traits":traits,"cost":cost.to_string(),"power":if kind == "フォロワー" {"1"} else {"-"},"hp":if kind == "フォロワー" {"10"} else {"-"},"text":"","sections":[]}]}).to_string());
            snapshot.push('\n');
            input["documents"].as_array_mut().unwrap().push(json!([format!("{id}.yaml"),json!({"format":1_u8,"kind":"fixture_cards","cards":{id:{"status":"complete"}}}).to_string()]));
        }
        repository::selection_with_rules_from(&snapshot, &keywords, &input)
    })
}
fn printings(sample: &str) -> Vec<String> {
    let id = &prepared().current[sample].card_id;
    prepared()
        .current
        .iter()
        .filter(|(_, c)| &c.card_id == id)
        .map(|(number, _)| number.clone())
        .collect()
}
fn load_stand_ins(game: &mut Game) {
    let empty = WellFormedCardProgram::check(CardProgram {
        abilities: vec![],
        card_play_costs: vec![],
    })
    .unwrap();
    for (number, ..) in STAND_INS {
        game.load_internal_card(number, &empty).unwrap();
    }
}
fn game(initial: &Value) -> Game {
    let mut game = Game::from_selected_effects(
        prepared().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "payment-light",
    )
    .unwrap();
    load_stand_ins(&mut game);
    game
}
fn position(card: &str) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["field"] = json!([]);
    initial["players"]["P1"]["zones"]["hand"] =
        json!([{"id":"source","card":card},{"id":"fee","card":"pay-unit"}]);
    initial["players"]["P1"]["zones"]["deck"] = json!([{"id":"top1","card":"pay-unit"},{"id":"top2","card":"pay-unit"},{"id":"tail","card":"pay-unit"},{"id":"last","card":"pay-unit"}]);
    initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"pay-unit"}]);
    initial
}
fn answer(q: &DecisionView, mode: u64, accept: bool) -> Answer {
    match &q.domain {
        InputDomain::Modes { .. } => Answer::Modes(vec![ModeId(mode)]),
        InputDomain::OptionalCost => Answer::OptionalCost(accept),
        InputDomain::WardEntry { .. } => Answer::WardEntry(false),
        InputDomain::Targets(domain) => Answer::Targets(
            domain
                .members
                .iter()
                .filter(|member| member.card.is_some())
                .chain(domain.members.iter().filter(|member| member.card.is_none()))
                .take(usize::try_from(domain.cardinality.minimum.0.max(1)).unwrap())
                .map(|member| member.handle)
                .collect(),
        ),
        InputDomain::CostMaterials(domain) => Answer::CostMaterials(
            domain
                .members
                .iter()
                .take(usize::try_from(domain.cardinality.minimum.0).unwrap())
                .map(|m| m.handle)
                .collect(),
        ),
        InputDomain::Search(domain) => Answer::Search(SearchAnswer::Ungrouped(
            domain.cards.iter().map(|c| c.handle).collect(),
        )),
        InputDomain::Order(cards) => Answer::Order(cards.iter().map(|c| c.handle).collect()),
        _ => panic!("unexpected light payment question"),
    }
}
/// Card-specific assertions need to inspect a live decision before answering it.
fn until(
    game: &mut Game,
    mut play: CardPlay,
    mode: u64,
    accept: bool,
    stop: fn(&InputDomain) -> bool,
) -> (CardPlay, DecisionView) {
    loop {
        let CardPlay::Awaiting(q) = &play else {
            panic!("the inspected question is reached")
        };
        if stop(&q.domain) {
            let q = q.clone();
            return (play, q);
        }
        play = game
            .answer_internal_card(q.actor, q.token, answer(q, mode, accept))
            .unwrap();
    }
}
fn settle(game: &mut Game, mut play: CardPlay, mode: u64, accept: bool) {
    loop {
        while let CardPlay::Awaiting(q) = play {
            play = game
                .answer_internal_card(q.actor, q.token, answer(&q, mode, accept))
                .unwrap();
        }
        while game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
            game.resume_internal_card().unwrap();
        }
        let Some(q) = game.internal_pending_choice().unwrap() else {
            return;
        };
        let InputDomain::Pending(options) = &q.domain else {
            panic!("pending trigger")
        };
        play = game
            .answer_internal_card(q.actor, q.token, Answer::Pending(options[0].handle))
            .unwrap();
    }
}
fn play(game: &mut Game, mode: u64, accept: bool) {
    let result = game
        .play_internal_card("source", PlayerId { seat: 1 })
        .unwrap();
    settle(game, result, mode, accept);
}
#[test]
fn bp12_106_paid_mode_targets_a_card_beyond_the_free_cost_limit() {
    for number in printings("BP12-106") {
        let mut initial = position(&number);
        initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"pay-amulet"}]);
        let mut game = game(&initial);
        play(&mut game, 2, true);
        assert_eq!(
            game.projection(View::Referee).unwrap()["P2"]["field"],
            json!([]),
            "the paid six-cost limit includes an opposing amulet"
        );
    }
}
#[test]
fn bp12_007_pays_its_own_nature_card_into_ex_before_damage() {
    for number in printings("BP12-007") {
        let mut initial = position(&number);
        initial["players"]["P1"]["zones"]["field"] = json!([{"id":"nature","card":"pay-unit"}]);
        let mut game = game(&initial);
        let start = game
            .play_internal_card("source", PlayerId { seat: 1 })
            .unwrap();
        let (step, q) = until(&mut game, start, 1, true, |d| {
            matches!(d, InputDomain::CostMaterials(_))
        });
        let InputDomain::CostMaterials(domain) = &q.domain else {
            panic!("the requested decision domain is reached")
        };
        assert_eq!(
            domain.members.iter().map(|m| m.player).collect::<Vec<_>>(),
            vec![PlayerId { seat: 1 }],
            "{number}: only the payer's own Nature card is a cost candidate"
        );
        settle(&mut game, step, 1, true);
        let s = game.projection(View::Referee).unwrap();
        assert_eq!(
            s["P1"]["ex"],
            json!(["nature"]),
            "CR 10.4.3 limits an unspecified cost field to the payer's field"
        );
        assert_eq!(
            s["P2"]["field"],
            json!(["enemy"]),
            "the opponent's Nature card cannot pay the cost"
        );
        assert_eq!(
            s["objects"]["enemy"]["damage"], 3_i64,
            "the selected follower receives the paid damage"
        );
    }
}
