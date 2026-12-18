use super::*;
use std::{fs::read_to_string, path::PathBuf};
use sve_engine::game::internal::DecisionView;

const CONTROLS: [(&str, &str, &str, u8); 7] = [
    ("dragon-three", "ドラゴン", "フォロワー", 3),
    ("dragon-five", "ドラゴン", "フォロワー", 5),
    ("dragon-seven", "ドラゴン", "スペル", 7),
    ("dragon-eight", "ドラゴン", "フォロワー", 8),
    ("other-seven", "ニュートラル", "フォロワー", 7),
    ("amulet", "ニュートラル", "アミュレット", 1),
    ("spell", "ニュートラル", "スペル", 1),
];

fn prepared() -> &'static SelectedEffects {
    static READY: OnceLock<SelectedEffects> = OnceLock::new();
    READY.get_or_init(|| {
        let (mut snapshot, keywords, mut input) = inputs().clone();
        for (number, class, kind, cost) in CONTROLS {
            let follower = kind == "フォロワー";
            snapshot.push_str(&json!({"number":number,"faces":[{
                "name":number,"card_class":class,"card_type":kind,"traits":[],
                "cost":cost.to_string(),"power":if follower {"2"} else {"-"},
                "hp":if follower {"3"} else {"-"},"text":null,"sections":[]
            }]}).to_string());
            snapshot.push('\n');
            input["documents"].as_array_mut().unwrap().push(json!([
                format!("{number}.yaml"),
                json!({"format":1_u8,"kind":"fixture_cards","cards":{number:{"status":"complete"}}}).to_string()
            ]));
        }
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../authored/rules/engine/index.yaml");
        let mut rules: Value = serde_saphyr::from_str(&read_to_string(path).unwrap()).unwrap();
        rules["input"] = rule_fixtures::rules(&snapshot, json!([]), json!([]))["input"].clone();
        repository::select_with_rules(&snapshot, &keywords, &input, &rules.to_string(),).unwrap()
    })
}

fn fixture(state: &Value) -> Game {
    let mut game = Game::from_selected_effects(
        prepared().clone(),
        state,
        &Value::Null,
        &Value::Null,
        "observe-filter",
    )
    .unwrap();
    let empty = WellFormedCardProgram::check(CardProgram {
        abilities: vec![],
        card_play_costs: vec![],
    })
    .unwrap();
    for (number, ..) in CONTROLS {
        game.load_internal_card(number, &empty).unwrap();
    }
    game
}

fn awaiting(play: CardPlay) -> DecisionView {
    let CardPlay::Awaiting(question) = play else {
        panic!("printed decision")
    };
    question
}

fn settle_entry(game: &mut Game, play: CardPlay) -> CardPlay {
    if let CardPlay::Awaiting(q) = &play
        && matches!(q.domain, InputDomain::WardEntry { .. })
    {
        return game
            .answer_internal_card(q.actor, q.token, Answer::WardEntry(false))
            .unwrap();
    }
    play
}

fn trigger(game: &mut Game, number: &str) -> DecisionView {
    let play = game
        .play_internal_card("source", PlayerId { seat: 1 })
        .unwrap();
    assert!(
        matches!(settle_entry(game, play), CardPlay::Entered(_)),
        "printed permanent enters before its trigger"
    );
    let pending = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &pending.domain else {
        panic!("fanfare")
    };
    let handle = options.iter().find(|o| o.card == number).unwrap().handle;
    awaiting(
        game.answer_internal_card(pending.actor, pending.token, Answer::Pending(handle))
            .unwrap(),
    )
}

fn finish_order(game: &mut Game, q: &DecisionView) {
    let InputDomain::Order(cards) = &q.domain else {
        panic!("private bottom ordering")
    };
    resolved(
        game.answer_internal_card(
            q.actor,
            q.token,
            Answer::Order(cards.iter().rev().map(|c| c.handle).collect()),
        )
        .unwrap(),
    );
}

#[test]
fn bp01_149_cannot_select_a_silenced_printed_ward() {
    let mut state = draw_position();
    state["players"]["P1"]["zones"]["field"] = json!([
        {"id":"source","card":"BP01-149"},
        {"id":"silenced","card":"BP01-086","state":{"silenced":true}}
    ]);
    let mut game = fixture(&state);
    let before = game.projection(View::Referee).unwrap();
    assert!(
        game.activate_internal_card("source", AbilityId(4), PlayerId { seat: 1 })
            .is_err(),
        "silenced printed Ward is not an effective keyword"
    );
    assert_eq!(
        game.projection(View::Referee).unwrap(),
        before,
        "failed feasibility pays no PP or sacrifice"
    );
}

#[test]
fn bp13_040_empty_deck_uses_the_shared_as_much_as_possible_rule() {
    let mut state = draw_position();
    state["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":"BP13-040"}]);
    state["players"]["P1"]["zones"]["deck"] = json!([]);
    let mut game = fixture(&state);
    let q = trigger(&mut game, "BP13-040");
    let InputDomain::Targets(domain) = &q.domain else {
        panic!("empty observed choice")
    };
    assert!(
        domain.members.is_empty(),
        "an empty Look creates no candidates"
    );
    assert_eq!(
        domain.cardinality.minimum,
        Nat(0),
        "CR 1.3.2 lowers resolution minimum to the available capacity"
    );
    assert_eq!(
        domain.cardinality.maximum,
        Some(Nat(1)),
        "printed maximum remains one"
    );
    let result = game
        .answer_internal_card(q.actor, q.token, Answer::Targets(vec![]))
        .unwrap();
    if let CardPlay::Awaiting(order) = result {
        finish_order(&mut game, &order);
    } else {
        resolved(result);
    }
    let view = game.projection(View::Referee).unwrap();
    assert_eq!(
        view["P1"]["cemetery"],
        json!([]),
        "no unavailable card is moved"
    );
    assert_eq!(
        view["P1"]["deck"],
        json!([]),
        "the empty remainder stays empty"
    );
}

#[test]
fn bp01_149_filters_static_ward_and_tracks_the_provider_being_silenced() {
    for silenced in [false, true] {
        let mut state = draw_position();
        state["players"]["P1"]["zones"]["field"] = json!([
            {"id":"source","card":"BP01-149"},
            {"id":"provider","card":"BP20-072","state":{"silenced":silenced}},
            {"id":"orca","card":"BP02-T05"},
            {"id":"plain","card":"BP01-034"}
        ]);
        let mut game = fixture(&state);
        let before = game.projection(View::Referee).unwrap();
        let play = game.activate_internal_card("source", AbilityId(4), PlayerId { seat: 1 });
        if silenced {
            assert!(
                play.is_err(),
                "without its provider the Orca has no Ward and cannot be selected"
            );
            assert_eq!(
                game.projection(View::Referee).unwrap(),
                before,
                "failed target feasibility pays no activation cost"
            );
            continue;
        }
        let q = awaiting(play.unwrap());
        let InputDomain::Targets(domain) = &q.domain else {
            panic!("effective Ward targets")
        };
        assert_eq!(
            domain.members.len(),
            1_usize,
            "only the follower receiving static Ward qualifies"
        );
        assert_eq!(domain.members[0].card.as_deref(), Some("BP02-T05"));
        resolved(
            game.answer_internal_card(
                q.actor,
                q.token,
                Answer::Targets(vec![domain.members[0].handle]),
            )
            .unwrap(),
        );
        let view = game.projection(View::Referee).unwrap();
        assert_eq!(view["objects"]["orca"]["power"], 4_u8);
        assert_eq!(view["objects"]["orca"]["hp"], 4_u8);
    }
}
