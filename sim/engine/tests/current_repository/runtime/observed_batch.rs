use super::*;
use alloc::collections::BTreeMap;
use serde_json::Map;
use std::{fs::read_to_string, path::PathBuf};
use sve_engine::game::player::{DecisionShape, QuestionShape, SubmissionKind};

const CONTROLS: [(&str, &str, &str, &str, u8); 9] = [
    ("fairy", "外部童話", "フォロワー", "童話", 1),
    ("hunter", "外部狩人", "フォロワー", "狩人", 1),
    ("nature", "外部自然", "フォロワー", "自然", 1),
    ("machine", "外部機械", "フォロワー", "機械", 1),
    ("academy", "外部学院", "フォロワー", "学院", 1),
    ("levion", "外部レヴィオン", "フォロワー", "レヴィオン", 1),
    ("wrong", "外部高コスト", "フォロワー", "", 6),
    ("amulet", "外部護符", "アミュレット", "", 1),
    ("producer", "外部破壊元", "フォロワー", "", 1),
];

struct Fixture {
    selected: SelectedEffects,
    bases: BTreeMap<String, WellFormedCardProgram>,
}

fn add_controls(snapshot: &mut String, input: &mut Value) {
    for (number, name, kind, trait_name, cost) in CONTROLS {
        let follower = kind == "フォロワー";
        snapshot.push_str(&json!({"number":number,"faces":[{
            "name":name,"card_class":"ニュートラル","card_type":kind,
            "traits":if trait_name.is_empty() {vec![]} else {vec![trait_name]},"cost":cost.to_string(),
            "power":if follower {"1"} else {"-"},"hp":if follower {"2"} else {"-"},"text":null,"sections":[]
        }]}).to_string());
        snapshot.push('\n');
        input["documents"].as_array_mut().unwrap().push(json!([
            format!("{number}.yaml"), json!({"format":1_u8,"kind":"fixture_cards","cards":{number:{"status":"complete"}}}).to_string()
        ]));
    }
}

fn add_bases(snapshot: &mut String, input: &mut Value) -> BTreeMap<String, WellFormedCardProgram> {
    let mut tree = expanded::tree().clone();
    let template = tree["cards"]["synthetic-evolution"].clone();
    let mut cards = Map::new();
    let mut programs = Map::new();
    let base = "regina-base";
    let record = snapshot
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        // The SP09a printing shows a collab name; its card's construction name is CP02-070's.
        .find(|record| record["number"] == "CP02-070")
        .unwrap();
    // The base only produces evolution; unrelated real base abilities remain unadmitted.
    snapshot.push_str(
        &json!({"number":base,"faces":[{
            "name":record["faces"][0]["name"],"card_class":record["faces"][0]["card_class"],
            "card_type":"フォロワー","cost":"1","power":"1","hp":"1",
            "traits":[],"text":null,"sections":[]
        }]})
        .to_string(),
    );
    snapshot.push('\n');
    cards.insert(base.into(), json!({"status":"complete"}));
    programs.insert(base.into(), template);
    input["documents"].as_array_mut().unwrap().push(json!([
        "observed-batch-base.yaml",
        json!({"format":1_u8,"kind":"fixture_cards","cards":cards}).to_string()
    ]));
    tree["cards"] = Value::Object(programs);
    lowerer().lower(&tree).unwrap()
}

fn prepared() -> &'static Fixture {
    static READY: OnceLock<Fixture> = OnceLock::new();
    READY.get_or_init(|| {
        let (mut snapshot, keywords, mut input) = inputs().clone();
        add_controls(&mut snapshot, &mut input);
        let bases = add_bases(&mut snapshot, &mut input);
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../authored/rules/engine/index.yaml");
        let mut rules: Value = serde_saphyr::from_str(&read_to_string(path).unwrap()).unwrap();
        rules["input"] = rule_fixtures::rules(&snapshot, json!([]), json!([]))["input"].clone();
        let selected = repository::select_with_rules(
            &snapshot,
            &keywords,
            &input,
            &rules.to_string(),
        )
        .unwrap();
        Fixture { selected, bases }
    })
}

fn position(number: &str, zone: &str, picked: &str, n: u8) -> Value {
    let mut state = draw_position();
    state["players"]["P1"]["zones"][zone] = json!([{"id":"source","card":number}]);
    let mut deck = vec![json!({"id":"picked","card":picked})];
    deck.extend((1..n).map(|i| json!({"id":format!("rest{i}"),"card":"wrong"})));
    deck.push(json!({"id":"tail","card":picked}));
    state["players"]["P1"]["zones"]["deck"] = json!(deck);
    state
}

fn game(state: &Value) -> Game {
    let mut game = Game::from_selected_effects(
        prepared().selected.clone(),
        state,
        &Value::Null,
        &Value::Null,
        "observed-batch",
    )
    .unwrap();
    let empty = WellFormedCardProgram::check(CardProgram {
        abilities: vec![],
        card_play_costs: vec![],
    })
    .unwrap();
    for (number, ..) in CONTROLS {
        if number != "producer" {
            game.load_internal_card(number, &empty).unwrap();
        }
    }
    for (number, program) in &prepared().bases {
        game.load_internal_card(number, program).unwrap();
    }
    game.load_internal_card(
        "producer",
        &producer(Action::Destroy {
            objects: subjects(),
        }),
    )
    .unwrap();
    game
}

fn accept(game: &mut Game, mut play: CardPlay) -> CardPlay {
    loop {
        let CardPlay::Awaiting(q) = &play else {
            return play;
        };
        let answer = match q.domain {
            InputDomain::DeclareName(_) => panic!("unexpected card name declaration"),
            InputDomain::DiceReroll { .. } => panic!("unexpected fixture dice reroll"),
            InputDomain::OptionalCost => Answer::OptionalCost(true),
            InputDomain::WardEntry { .. } => Answer::WardEntry(false),
            InputDomain::Abilities(_)
            | InputDomain::ResourceEntryPayment { .. }
            | InputDomain::Quick { .. }
            | InputDomain::CostMaterials(_)
            | InputDomain::BeforeDraw
            | InputDomain::Pending(_)
            | InputDomain::TriggerQuota(_)
            | InputDomain::Integer(_)
            | InputDomain::Order(_)
            | InputDomain::DamageReplacements(_)
            | InputDomain::DriveTrigger { .. }
            | InputDomain::Search(_)
            | InputDomain::SearchPartition(_)
            | InputDomain::Distribution(_)
            | InputDomain::SearchReplacement
            | InputDomain::Targets(_)
            | InputDomain::TokenCapacity { .. }
            | InputDomain::Modes { .. } => return play,
        };
        play = game.answer_internal_card(q.actor, q.token, answer).unwrap();
    }
}

fn trigger(game: &mut Game, number: &str, line: u64) -> CardPlay {
    let q = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &q.domain else {
        panic!("printed trigger")
    };
    let o = options
        .iter()
        .find(|o| o.card == number && o.line == line)
        .unwrap();
    let play = game
        .answer_internal_card(q.actor, q.token, Answer::Pending(o.handle))
        .unwrap();
    accept(game, play)
}

fn choose(game: &mut Game, play: CardPlay, expected: &str) {
    let CardPlay::Awaiting(q) = play else {
        panic!("private observed selection")
    };
    let InputDomain::Targets(domain) = &q.domain else {
        panic!("private candidates")
    };
    assert!(
        game.internal_decision(View::P2).is_none(),
        "opponents cannot see private choices"
    );
    let handle = domain
        .members
        .iter()
        .find(|m| m.card.as_deref() == Some(expected))
        .unwrap()
        .handle;
    game.answer_internal_card(q.actor, q.token, Answer::Targets(vec![u64::MAX]))
        .unwrap_err();
    resolved(
        game.answer_internal_card(q.actor, q.token, Answer::Targets(vec![handle]))
            .unwrap(),
    );
}

fn assert_remainder(game: &Game, n: u8, destination: &str) {
    let view = game.projection(View::Referee).unwrap();
    assert!(
        view["P1"][destination]
            .as_array()
            .unwrap()
            .contains(&json!("picked")),
        "the chosen observed card reaches its destination"
    );
    for i in 1..n {
        assert!(
            view["P1"]["cemetery"]
                .as_array()
                .unwrap()
                .contains(&json!(format!("rest{i}"))),
            "only unchosen observed cards go to cemetery"
        );
    }
    assert_eq!(
        view["P1"]["deck"],
        json!(["tail"]),
        "the unobserved tail stays in the deck"
    );
    assert!(
        !game.projection(View::P2).unwrap()["known_cards"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["id"] == "tail"),
        "the unobserved tail stays hidden"
    );
}

fn destroy_all(game: &mut Game) {
    resolved(
        game.activate_internal_card("producer", AbilityId(1), PlayerId { seat: 1 })
            .unwrap(),
    );
    game.resume_internal_card().unwrap();
}

fn geno_position(number: &str, zone: &str, count: u8) -> Value {
    let mut initial = position(number, zone, "BP13-028", count);
    initial["players"]["P1"]["pp"]["current"] = json!(3_u8);
    initial["players"]["P2"]["zones"]["field"] = json!([{"id":"fafnir","card":"BP18-061"}]);
    initial
}

fn take_geno_from_deck(game: &mut Game, number: &str) {
    let CardPlay::Awaiting(question) = trigger(game, number, 1) else {
        panic!("observed selection");
    };
    let InputDomain::Targets(domain) = &question.domain else {
        panic!("observed selection");
    };
    game.advance_player_input();
    assert_eq!(
        player_presentation::answer(game, Answer::Targets(vec![domain.members[0].handle])),
        SubmissionKind::Applied,
        "taking the observed card from the deck is accepted"
    );
}

fn play_geno_with_evolved_material(game: &mut Game) {
    player_presentation::declare(game, "BP13-028");
    assert_eq!(
        player_presentation::answer(game, Answer::OptionalCost(true)),
        SubmissionKind::Applied,
        "choosing to pay the exchange cost is accepted"
    );
    let QuestionShape::Decision(DecisionShape::CostMaterials(domain)) =
        player_presentation::question(game).shape
    else {
        panic!("exchange material choice");
    };
    let material = domain
        .members
        .iter()
        .find(|member| member.card.as_deref() == Some("BP13-030"))
        .unwrap()
        .handle;
    assert_eq!(
        player_presentation::answer(game, Answer::CostMaterials(vec![material])),
        SubmissionKind::Applied,
        "the evolved follower pays the exchange cost even though it is banished instead"
    );
    let after = state(game);
    assert!(
        after["P1"]["field"].as_array().unwrap().contains(&json!("picked")),
        "the discounted card enters the field"
    );
    assert_eq!(after["P1"]["banish"], json!(["mime"]), "the replacement banishes the evolved follower");
    assert_eq!(after["P1"]["evolve_deck"], json!(["form"]), "the evolved card returns to the evolve deck");
    assert_eq!(after["objects"]["form"]["face_up"], true, "the returned evolved card is face up");
}

#[test]
fn bp13_031_evolution_leaves_geno_playable_with_replaced_evolved_material() {
    let mut initial = geno_position("BP13-030", "field", 4);
    initial["players"]["P1"]["zones"]["field"][0]["id"] = json!("mime");
    initial["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"form","card":"BP13-031"}]);
    let mut game = game(&initial);
    assert_eq!(
        game.internal_rule_action(
            &json!({"do":"evolve","source":"mime","evolve_card":"form","pay":{"pp":1_u8}})
        )
        .unwrap()
        .outcome,
        "resolved"
    );
    take_geno_from_deck(&mut game, "BP13-031");
    let QuestionShape::Decision(DecisionShape::Order(order)) =
        player_presentation::question(&game).shape
    else {
        panic!("deck order choice");
    };
    let handles = order.cards.iter().map(|card| card.handle).collect();
    assert_eq!(
        player_presentation::answer(&mut game, Answer::Order(handles)),
        SubmissionKind::Applied
    );
    assert_eq!(state(&game)["P1"]["deck"], json!(["tail", "rest1", "rest2", "rest3"]));
    play_geno_with_evolved_material(&mut game);
    assert_eq!(state(&game)["P1"]["pp"]["current"], 1_u8);
}

#[test]
fn sd06_001_fanfare_puts_an_observed_amulet_on_field_then_its_own_simultaneous_departure_still_triggers()
 {
    let mut state = position("SD06-001", "hand", "amulet", 4);
    state["players"]["P1"]["zones"]["field"] = json!([{"id":"producer","card":"producer"}]);
    let mut game = game(&state);
    let entry_play = game
        .play_internal_card("source", PlayerId { seat: 1 })
        .unwrap();
    assert!(
        matches!(entry_play, CardPlay::Entered(_)),
        "the printed follower enters"
    );
    let play = trigger(&mut game, "SD06-001", 2);
    choose(&mut game, play, "amulet");
    assert_remainder(&game, 4, "field");
    game.resume_internal_card().unwrap();
    destroy_all(&mut game);
    let departure_play = trigger(&mut game, "SD06-001", 1);
    resolved(departure_play);
    assert_eq!(
        game.projection(View::Referee).unwrap()["P2"]["leader"]["life"],
        18_u8
    );
}

#[test]
fn cp02_036_full_ex_keeps_a_failed_selection_in_the_milled_remainder() {
    let mut state = position("CP02-036", "hand", "fairy", 3);
    state["players"]["P1"]["zones"]["ex"] = json!(
        (0_u8..5)
            .map(|i| json!({"id":format!("ex{i}"),"card":"amulet"}))
            .collect::<Vec<_>>()
    );
    let mut game = game(&state);
    let entry_play = game
        .play_internal_card("source", PlayerId { seat: 1 })
        .unwrap();
    assert!(
        matches!(entry_play, CardPlay::Entered(_)),
        "the printed follower enters"
    );
    let play = trigger(&mut game, "CP02-036", 2);
    choose(&mut game, play, "fairy");
    assert_eq!(
        game.projection(View::Referee).unwrap()["P1"]["cemetery"],
        json!(["picked", "rest1", "rest2"])
    );
}
