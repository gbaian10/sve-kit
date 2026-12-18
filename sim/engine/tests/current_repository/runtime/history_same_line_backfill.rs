
use crate::{expanded, rule_fixtures};
use super::*;
use serde_json::Map;
use std::{fs::read_to_string, path::PathBuf};

fn position(card: &str, zone: &str) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"][zone] = json!([{"id":"source","card":card}]);
    initial["players"]["P1"]["zones"]["deck"] = json!([{"id":"drawn","card":"BP01-037"}]);
    initial
}

fn trigger(game: &mut Game, card: &str) -> CardPlay {
    let q = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &q.domain else {
        panic!("printed trigger")
    };
    assert_eq!(options.len(), 1_usize, "one printed ability is pending");
    assert_eq!(
        options[0].card, card,
        "the actual printing supplies the ability"
    );
    game.answer_internal_card(q.actor, q.token, Answer::Pending(options[0].handle))
        .unwrap()
}

fn target(game: &mut Game, play: CardPlay) {
    let CardPlay::Awaiting(q) = play else {
        panic!("formal target")
    };
    let InputDomain::Targets(domain) = &q.domain else {
        panic!("formal target domain")
    };
    assert_eq!(
        domain.members.len(),
        1_usize,
        "only the enemy follower is eligible"
    );
    resolved(
        game.answer_internal_card(
            q.actor,
            q.token,
            Answer::Targets(vec![domain.members[0].handle]),
        )
        .unwrap(),
    );
}

// Real Repair Modes commit actual card plays without consuming field capacity.
fn add_priors(initial: &mut Value, count: usize) {
    let mut ex = initial["players"]["P1"]["zones"]["ex"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    for n in 0..count {
        ex.push(json!({"id":format!("prior{n}"),"card":"BP07-T02"}));
    }
    initial["players"]["P1"]["zones"]["ex"] = json!(ex);
}

fn play_priors(game: &mut Game, count: usize) {
    for n in 0..count {
        resolved(
            game.play_internal_card(&format!("prior{n}"), actor())
                .unwrap(),
        );
        game.resume_internal_card().unwrap();
    }
}

// Only the external base is synthetic; PR-102 and SD01-004 keep their complete real program.
fn rose_game(initial: &Value) -> Game {
    struct Fixture {
        selected: SelectedEffects,
        base: WellFormedCardProgram,
    }
    static FIXTURE: OnceLock<Fixture> = OnceLock::new();
    let fixture = FIXTURE.get_or_init(|| {
        let (snapshot, keywords, mut input) = inputs().clone();
        let mut snapshot = snapshot.trim_end().to_owned();
        let card = snapshot.lines().map(|line| serde_json::from_str::<Value>(line).unwrap())
            .find(|card| card["number"] == "PR-102").unwrap();
        let mut face = card["faces"][0].clone();
        face["card_type"] = json!("フォロワー");
        face["cost"] = json!("1");
        face["text"] = Value::Null;
        face["sections"] = json!([]);
        snapshot.push('\n');
        snapshot.push_str(&json!({"number":"backfill-rose-base","faces":[face]}).to_string());
        input["documents"].as_array_mut().unwrap().push(json!(["backfill-rose-base.yaml",
            "format: 1\nkind: fixture_cards\ncards:\n  backfill-rose-base:\n    status: complete\n"]));
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut rules: Value = serde_saphyr::from_str(&read_to_string(root.join("authored/rules/engine/index.yaml")).unwrap()).unwrap();
        rules["input"] = rule_fixtures::rules(&snapshot, json!([]), json!([]))["input"].clone();
        let selected = repository::select_with_rules(&snapshot, &keywords, &input,
            &rules.to_string(),).unwrap();
        let mut tree = expanded::tree().clone();
        let mut cards = Map::new();
        cards.insert("backfill-rose-base".into(), tree["cards"]["synthetic-evolution"].clone());
        tree["cards"] = Value::Object(cards);
        let mut programs = lowerer().lower(&tree).unwrap();
        Fixture { selected, base: programs.remove("backfill-rose-base").unwrap() }
    });
    let mut game = Game::from_selected_effects(
        fixture.selected.clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "backfill-rose",
    )
    .unwrap();
    game.load_internal_card("backfill-rose-base", &fixture.base)
        .unwrap();
    game
}

#[test]
fn pr102_and_sd01_004_evolution_bounce_then_draw_without_counting_evolution_as_a_play() {
    for card in ["PR-102", "SD01-004"] {
        for prior in [2_usize, 3] {
            let mut initial = position("backfill-rose-base", "field");
            initial["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"form","card":card}]);
            initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"BP01-037"}]);
            add_priors(&mut initial, prior);
            let mut game = rose_game(&initial);
            play_priors(&mut game, prior);
            assert_eq!(
                game.internal_rule_action(
                    &json!({"do":"evolve","source":"source","evolve_card":"form","pay":{"pp":1_u8}})
                )
                .unwrap()
                .outcome,
                "resolved"
            );
            let choice = trigger(&mut game, card);
            target(&mut game, choice);
            game.resume_internal_card().unwrap();
            let state = game.projection(View::Referee).unwrap();
            assert_eq!(state["P2"]["field"], json!([]));
            assert_eq!(state["P2"]["hand"], json!(["enemy"]));
            assert_eq!(
                state["P1"]["hand"],
                if prior == 3 {
                    json!(["drawn"])
                } else {
                    json!([])
                },
                "evolution is not a CardPlayed event for Combo"
            );
            assert_eq!(
                state["P1"]["deck"],
                if prior == 3 {
                    json!([])
                } else {
                    json!(["drawn"])
                }
            );
        }
    }
}
