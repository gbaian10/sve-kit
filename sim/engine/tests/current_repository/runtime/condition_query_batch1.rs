use super::*;
use std::{fs::read_to_string, path::PathBuf};

const CONTROLS: [(&str, &str, &[&str], u8); 12] = [
    ("plain", "普通の仲間", &[], 2),
    ("evolution-BP03-003", "コスモスファング", &[], 1),
    ("wilderness", "荒野の仲間", &["荒野"], 2),
    ("garyu", "覇道の龍人・ガリュウ", &[], 2),
    ("pirate", "八獄の盗賊", &["盗賊", "八獄"], 2),
    ("seiun", "セイウンスカイ", &["ウマ娘"], 2),
    ("queen", "テストのクイーンヴァンパイア", &[], 2),
    ("garmieux", "テストのガルミーユ", &[], 2),
    ("uzuki", "テストの島村卯月", &[], 2),
    ("rin", "テストの渋谷凛", &[], 2),
    ("vampire", "吸血鬼の仲間", &["吸血鬼"], 2),
    ("large", "五費の仲間", &[], 5),
];
fn prepared() -> &'static SelectedEffects {
    static READY: OnceLock<SelectedEffects> = OnceLock::new();
    READY.get_or_init(|| {
        let(mut snapshot,keywords,mut input)=inputs().clone();
        for(number,name,traits,cost) in CONTROLS {
            snapshot.push_str(&json!({"number":number,"faces":[{"name":name,"card_class":"ニュートラル","card_type":"フォロワー","traits":traits,"cost":cost.to_string(),"power":"3","hp":"6","text":null,"sections":[]}]}).to_string());snapshot.push('\n');
            input["documents"].as_array_mut().unwrap().push(json!([format!("{number}.yaml"),json!({"format":1_u8,"kind":"fixture_cards","cards":{number:{"status":"complete"}}}).to_string()]));
        }
        snapshot.push_str(&json!({"number":"external-form-BP15-084","faces":[{"name":"愛絶の崇拝者","card_class":"ニュートラル","card_type":"フォロワー・エボルヴ","traits":[],"cost":"-","power":"3","hp":"6","text":null,"sections":[]}]}).to_string());
        snapshot.push('\n');
        input["documents"].as_array_mut().unwrap().push(json!(["external-form.yaml",json!({"format":1_u8,"kind":"fixture_cards","cards":{"external-form-BP15-084":{"status":"complete"}}}).to_string()]));
        let path=PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../authored/rules/engine/index.yaml");
        let mut rules:Value=serde_saphyr::from_str(&read_to_string(path).unwrap()).unwrap();
        rules["input"]=rule_fixtures::rules(&snapshot,json!([]),json!([]))["input"].clone();
        repository::select_with_rules(&snapshot,&keywords,&input,&rules.to_string(),).unwrap()
    })
}
fn position(number: &str, zone: &str) -> Value {
    let mut state = draw_position();
    state["players"]["P1"]["zones"][zone] = json!([{"id":"source","card":number}]);
    state["players"]["P1"]["zones"]["deck"] =
        json!([{"id":"draw","card":"plain"},{"id":"tail","card":"plain"}]);
    state["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"plain"}]);
    state
}
fn fixture(state: &Value) -> Game {
    let mut game = Game::from_selected_effects(
        prepared().clone(),
        state,
        &Value::Null,
        &Value::Null,
        "query-batch1",
    )
    .unwrap();
    let empty = WellFormedCardProgram::check(CardProgram {
        abilities: vec![],
        card_play_costs: vec![],
    })
    .unwrap();
    for (number, ..) in CONTROLS {
        // The external evolution producer receives its intrinsic program below.
        if number != "evolution-BP03-003" {
            game.load_internal_card(number, &empty).unwrap();
        }
    }
    game.load_internal_card("external-form-BP15-084", &empty)
        .unwrap();
    let mut tree = expanded::tree().clone();
    tree["cards"] = json!({"evolution-BP03-003":tree["cards"]["synthetic-evolution"]});
    let program = lowerer()
        .lower(&tree)
        .unwrap()
        .remove("evolution-BP03-003")
        .unwrap();
    game.load_internal_card("evolution-BP03-003", &program)
        .unwrap();
    game
}
fn finish(game: &mut Game, mut play: CardPlay, targets: &[&str]) -> CardPlay {
    let mut next = targets.iter();
    while let CardPlay::Awaiting(q) = &play {
        let answer = match &q.domain {
            InputDomain::DeclareName(_) => panic!("unexpected card name declaration"),
            InputDomain::DiceReroll { .. } => panic!("unexpected fixture dice reroll"),
            InputDomain::WardEntry { .. } => Answer::WardEntry(false),
            InputDomain::OptionalCost => Answer::OptionalCost(true),
            InputDomain::CostMaterials(d) => Answer::CostMaterials(
                d.members
                    .iter()
                    .take(usize::try_from(d.cardinality.minimum.0).unwrap())
                    .map(|m| m.handle)
                    .collect(),
            ),
            InputDomain::Targets(d) if d.members.is_empty() && d.cardinality.minimum == Nat(0) => {
                Answer::Targets(vec![])
            }
            InputDomain::Targets(d) => {
                let Some(wanted) = next.next() else {
                    panic!("each target has an independent printed expectation")
                };
                let handle = d
                    .members
                    .iter()
                    .find(|m| m.card.as_deref() == Some(*wanted))
                    .unwrap()
                    .handle;
                Answer::Targets(vec![handle])
            }
            InputDomain::Abilities(_)
            | InputDomain::ResourceEntryPayment { .. }
            | InputDomain::Quick { .. }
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
            | InputDomain::TokenCapacity { .. }
            | InputDomain::Modes { .. } => panic!("unexpected printed question"),
        };
        play = game.answer_internal_card(q.actor, q.token, answer).unwrap();
    }
    assert!(
        next.next().is_none(),
        "every expected target question was asked"
    );
    play
}
fn trigger(game: &mut Game, number: &str, targets: &[&str]) -> CardPlay {
    let q = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &q.domain else {
        panic!("printed trigger")
    };
    let handle = options.iter().find(|o| o.card == number).unwrap().handle;
    let play = game
        .answer_internal_card(q.actor, q.token, Answer::Pending(handle))
        .unwrap();
    finish(game, play, targets)
}

#[test]
fn bp03_003_real_form_returns_an_ordinary_target_but_destroys_an_evolved_target() {
    for evolved in [false, true] {
        let mut state = position("evolution-BP03-003", "field");
        state["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"form","card":"BP03-003"}]);
        let enemy = if evolved { "BP07-031" } else { "plain" };
        state["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":enemy,"state":{"evolved":evolved,"evolved_with":if evolved {json!("enemy-form")} else {Value::Null}}}]);
        if evolved {
            state["players"]["P2"]["zones"]["evolution"] =
                json!([{"id":"enemy-form","card":"BP07-032"}]);
        }
        let mut game = fixture(&state);
        assert_eq!(
            game.internal_rule_action(
                &json!({"do":"evolve","source":"source","evolve_card":"form","pay":{"pp":1_u8}})
            )
            .unwrap()
            .outcome,
            "resolved"
        );
        resolved(trigger(&mut game, "BP03-003", &[enemy]));
        let view = game.projection(View::Referee).unwrap();
        assert_eq!(view["P2"]["field"], json!([]));
        assert_eq!(
            view["P2"][if evolved { "cemetery" } else { "hand" }],
            json!(["enemy"]),
            "the selected target's current evolved kind selects destruction or return"
        );
    }
}
