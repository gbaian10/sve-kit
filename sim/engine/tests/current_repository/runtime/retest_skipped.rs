use super::*;
use sve_engine::game::internal::{DecisionView, SearchAnswer};

const PLAYER: PlayerId = PlayerId { seat: 1 };

fn fixture() -> &'static SelectedEffects {
    static SELECTED: OnceLock<SelectedEffects> = OnceLock::new();
    SELECTED.get_or_init(|| {
        let (mut snapshot, keywords, mut input) = inputs().clone();
        // Minimal companions isolate class, trait and name filters from unrelated card text.
        for (number, name, class, kind, traits) in [
            ("retest-royal", "royal ally", "ロイヤル", "フォロワー", vec![]),
            ("retest-royal-amulet", "royal amulet", "ロイヤル", "アミュレット", vec![]),
            ("retest-neutral", "neutral ally", "ニュートラル", "フォロワー", vec![]),
            ("retest-machine", "machine card", "ニュートラル", "アミュレット", vec!["機械"]),
            ("retest-mono", "真紅の抗戦者・モノ", "ナイトメア", "フォロワー", vec![]),
            ("retest-tough", "durable enemy", "ニュートラル", "フォロワー", vec![]),
            ("retest-killer", "strong enemy", "ニュートラル", "フォロワー", vec![]),
            ("retest-idol", "idol card", "ニュートラル", "フォロワー", vec!["デレマス"]),
        ] {
            let follower = kind == "フォロワー";
            snapshot.push_str(
                &json!({"number":number,"faces":[{"name":name,"card_class":class,"card_type":kind,
                    "cost":"1","power":if number == "retest-killer" {"5"} else if follower {"1"} else {"-"},
                    "hp":match number { "retest-tough" => "9", "retest-killer" => "5", _ if follower => "1", _ => "-" },
                    "traits":traits,"text":null,"sections":[]}]})
                .to_string(),
            );
            snapshot.push('\n');
            input["documents"].as_array_mut().unwrap().push(json!([
                format!("{number}.yaml"),
                json!({"format":1_u8,"kind":"fixture_cards","cards":{number:{"status":"complete"}}}).to_string()
            ]));
        }
        // Same-name partners isolate evolution from the partners' own printed text.
        for (card, number, kind, cost) in [
            ("BP16-024", "retest-base-BP16-024", "フォロワー", "1"),
            ("BP19-022", "retest-form-BP19-022", "フォロワー・エボルヴ", "-"),
        ] {
            let record = snapshot
                .lines()
                .map(|line| serde_json::from_str::<Value>(line).unwrap())
                .find(|row| row["number"] == card)
                .unwrap();
            let face = &record["faces"][0];
            snapshot.push_str(
                &json!({"number":number,"faces":[{"name":face["name"],"card_class":face["card_class"],
                    "card_type":kind,"cost":cost,"power":"6","hp":"6",
                    "traits":face["traits"],"text":"","sections":[]}]})
                .to_string(),
            );
            snapshot.push('\n');
            input["documents"].as_array_mut().unwrap().push(json!([
                format!("{number}.yaml"),
                json!({"format":1_u8,"kind":"fixture_cards","cards":{number:{"status":"complete"}}}).to_string()
            ]));
        }
        repository::selection_with_rules_from(&snapshot, &keywords, &input)
    })
}

const COMPANIONS: [&str; 9] = [
    "retest-idol",
    "retest-form-BP19-022",
    "retest-royal",
    "retest-royal-amulet",
    "retest-neutral",
    "retest-machine",
    "retest-mono",
    "retest-tough",
    "retest-killer",
];

fn new_game(initial: &Value) -> Game {
    let mut game = Game::from_selected_effects(
        fixture().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "retest-skipped",
    )
    .unwrap();
    let empty = WellFormedCardProgram::check(CardProgram {
        abilities: vec![],
        card_play_costs: vec![],
    })
    .unwrap();
    for number in COMPANIONS {
        game.load_internal_card(number, &empty).unwrap();
    }
    game
}

fn position(card: &str) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":card}]);
    initial["players"]["P1"]["zones"]["deck"] = json!(
        (0_u8..5)
            .map(|i| json!({"id":format!("draw{i}"),"card":"BP01-171"}))
            .collect::<Vec<_>>()
    );
    initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"retest-tough"}]);
    initial
}

#[derive(Clone, Copy)]
struct Policy {
    mode: u64,
    targets: usize,
}

const ACCEPT: Policy = Policy {
    mode: 1,
    targets: 1,
};

fn answer(question: &DecisionView, policy: Policy) -> Answer {
    match &question.domain {
        InputDomain::Modes { .. } => Answer::Modes(vec![ModeId(policy.mode)]),
        InputDomain::WardEntry { .. } => Answer::WardEntry(false),
        InputDomain::OptionalCost => Answer::OptionalCost(true),
        InputDomain::Targets(domain) => Answer::Targets(
            domain
                .members
                .iter()
                .take(policy.targets)
                .map(|m| m.handle)
                .collect(),
        ),
        InputDomain::Search(domain) => Answer::Search(SearchAnswer::Ungrouped(
            domain
                .cards
                .first()
                .map(|m| vec![m.handle])
                .unwrap_or_default(),
        )),
        InputDomain::Order(cards) => Answer::Order(cards.iter().rev().map(|m| m.handle).collect()),
        InputDomain::CostMaterials(domain) => Answer::CostMaterials(
            domain
                .members
                .iter()
                .take(usize::try_from(domain.cardinality.minimum.0).unwrap())
                .map(|m| m.handle)
                .collect(),
        ),
        other => panic!("unexpected printed question: {other:?}"),
    }
}

fn finish(game: &mut Game, mut step: CardPlay, policy: Policy) {
    while let CardPlay::Awaiting(question) = step {
        let reply = answer(&question, policy);
        step = game
            .answer_internal_card(question.actor, question.token, reply)
            .unwrap();
    }
}

fn settle(game: &mut Game, policy: Policy) {
    loop {
        if game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
            game.resume_internal_card().unwrap();
        }
        let Some(question) = game.internal_pending_choice().unwrap() else {
            break;
        };
        let InputDomain::Pending(options) = &question.domain else {
            panic!("pending");
        };
        let step = game
            .answer_internal_card(
                question.actor,
                question.token,
                Answer::Pending(options[0].handle),
            )
            .unwrap();
        finish(game, step, policy);
    }
}

fn play(game: &mut Game, id: &str, policy: Policy) {
    let step = game.play_internal_card(id, PLAYER).unwrap();
    finish(game, step, policy);
    settle(game, policy);
}

fn activated(card: &str) -> AbilityId {
    fixture().current[card]
        .program
        .card()
        .abilities
        .iter()
        .find(|a| a.node.kind == AbilityKind::Activated)
        .unwrap()
        .node
        .id
}

fn activate(game: &mut Game, id: &str, card: &str, policy: Policy) {
    let step = game
        .activate_internal_card(id, activated(card), PLAYER)
        .unwrap();
    finish(game, step, policy);
    settle(game, policy);
}

fn deck(view: &Value) -> Vec<String> {
    view["P1"]["deck"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn ecp02_063_keeps_a_chosen_card_on_top_and_sends_the_rest_to_the_bottom() {
    for card in ["ECP02-063", "ECP02-SL31"] {
        let mut fanfare = new_game(&position(card));
        play(&mut fanfare, "source", ACCEPT);
        let order = deck(&state(&fanfare));
        assert_eq!(order.len(), 5);
        let seen = ["draw0", "draw1"];
        assert!(
            seen.contains(&order[0].as_str()),
            "one looked card stays on top"
        );
        assert!(
            seen.contains(&order[4].as_str()),
            "the other goes to the bottom"
        );
        assert_ne!(order[0], order[4]);
        assert_eq!(order[1..4], ["draw2", "draw3", "draw4"]);

        let mut initial = position(card);
        initial["players"]["P1"]["zones"]["hand"] = json!([]);
        initial["players"]["P1"]["zones"]["field"] = json!([{"id":"source","card":card}]);
        initial["players"]["P1"]["zones"]["ex"] = json!(
            (0_u8..3)
                .map(|i| json!({"id":format!("item{i}"),"card":"PR-155"}))
                .collect::<Vec<_>>()
        );
        initial["players"]["P1"]["zones"]["deck"] =
            json!([{"id":"idol","card":"retest-idol"},{"id":"tail","card":"BP01-171"}]);
        let mut game = new_game(&initial);
        activate(&mut game, "source", card, ACCEPT);
        let view = state(&game);
        assert_eq!(view["P1"]["hand"], json!(["idol"]));
        assert_eq!(deck(&view), ["tail"]);
        let public = game.projection(View::P2).unwrap();
        let known = public["known_cards"].as_array().unwrap();
        assert!(
            known.iter().any(|entry| entry["id"] == "idol"),
            "the chosen card is publicly revealed"
        );
        assert!(
            !known.iter().any(|entry| entry["id"] == "tail"),
            "the untouched deck card stays private"
        );
        assert_eq!(
            view["P1"]["ex"].as_array().unwrap().len(),
            1,
            "Lesson 2 banishes two items"
        );
        game.activate_internal_card("source", activated(card), PLAYER)
            .unwrap_err();
    }
}
