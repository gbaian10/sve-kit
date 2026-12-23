use super::*;
use alloc::collections::BTreeMap;

const CASES: [(&str, u64, &str); 3] = [
    ("ECP02-011", 6, "パッション"),
    ("CP03-004", 3, "アクアフォース"),
    ("CP03-006", 1, "アクアフォース"),
];

fn prepared() -> &'static (SelectedEffects, BTreeMap<String, WellFormedCardProgram>) {
    static PREPARED: OnceLock<(SelectedEffects, BTreeMap<String, WellFormedCardProgram>)> =
        OnceLock::new();
    PREPARED.get_or_init(|| {
        let (mut snapshot, keywords, mut input) = inputs().clone();
        let original = snapshot
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .find(|row| row["number"] == "CP03-006")
            .unwrap();
        let mut controls = vec![
            (
                "entry-plain".to_owned(),
                face("plain", "スペル", 1, "ニュートラル", &[]),
            ),
            (
                "entry-enemy".to_owned(),
                face("enemy", "フォロワー", 5, "ニュートラル", &[]),
            ),
            (
                "entry-aqua".to_owned(),
                face(
                    "aqua material",
                    "フォロワー",
                    1,
                    "ニュートラル",
                    &["アクアフォース"],
                ),
            ),
        ];
        let mut tree = expanded::tree().clone();
        let template = tree["cards"]["synthetic-evolution"].clone();
        tree["cards"] = json!({});
        for (number, cost, trait_id) in CASES {
            let traits = &[trait_id];
            let class = "ニュートラル";
            let kind = "フォロワー";
            controls.push((
                format!("{number}-match"),
                face("entry match", kind, cost, class, traits),
            ));
            controls.push((
                format!("{number}-high"),
                face(
                    "over cost",
                    kind,
                    cost.checked_add(1).unwrap(),
                    class,
                    traits,
                ),
            ));
            controls.push((
                format!("{number}-wrong"),
                face("entry match", "アミュレット", cost, class, traits),
            ));
            controls.push((
                format!("{number}-filter"),
                face("wrong filter", kind, cost, class, &[]),
            ));
        }
        let base_name = original["faces"][0]["name"].as_str().unwrap();
        controls.push((
            "CP03-006-base".to_owned(),
            face(base_name, "フォロワー", 1, "ニュートラル", &[]),
        ));
        tree["cards"]["CP03-006-base"] = template;
        for (number, card_face) in controls {
            append(&mut snapshot, &mut input, &number, &card_face);
        }
        (
            repository::selection_with_rules_from(&snapshot, &keywords, &input),
            lowerer().lower(&tree).unwrap(),
        )
    })
}
fn build(initial: &Value) -> Game {
    let (selected, programs) = prepared();
    let mut game = Game::from_selected_effects(
        selected.clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "hand-entry-light1",
    )
    .unwrap();
    let empty = WellFormedCardProgram::check(CardProgram {
        abilities: vec![],
        card_play_costs: vec![],
    })
    .unwrap();
    for number in ["entry-plain", "entry-enemy", "entry-aqua"] {
        game.load_internal_card(number, &empty).unwrap();
    }
    for (number, ..) in CASES {
        for suffix in ["match", "high", "wrong", "filter"] {
            game.load_internal_card(&format!("{number}-{suffix}"), &empty)
                .unwrap();
        }
    }
    game.load_internal_card("CP03-006-base", &programs["CP03-006-base"])
        .unwrap();
    game
}
fn finish(game: &mut Game, mut play: CardPlay, trace: &mut Vec<Vec<String>>) {
    while let CardPlay::Awaiting(question) = play {
        let answer = match &question.domain {
            InputDomain::Targets(domain) => {
                trace.push(
                    domain
                        .members
                        .iter()
                        .filter_map(|member| member.card.clone())
                        .collect(),
                );
                Answer::Targets(
                    domain
                        .members
                        .iter()
                        .take(usize::try_from(domain.cardinality.maximum.unwrap().0).unwrap())
                        .map(|member| member.handle)
                        .collect(),
                )
            }
            InputDomain::CostMaterials(domain) => Answer::CostMaterials(
                domain
                    .members
                    .iter()
                    .take(usize::try_from(domain.cardinality.minimum.0).unwrap())
                    .map(|m| m.handle)
                    .collect(),
            ),
            InputDomain::Order(cards) => {
                Answer::Order(cards.iter().rev().map(|c| c.handle).collect())
            }
            InputDomain::OptionalCost => Answer::OptionalCost(true),
            InputDomain::WardEntry { .. } => Answer::WardEntry(false),
            InputDomain::Integer(bounds) => Answer::Integer(bounds.maximum.unwrap()),
            _ => panic!("unexpected hand entry choice: {:?}", question.domain),
        };
        play = game
            .answer_internal_card(question.actor, question.token, answer)
            .unwrap();
    }
    assert!(
        !matches!(play, CardPlay::Cancelled),
        "the printed instruction has legal choices and payment"
    );
}
fn settle(game: &mut Game, trace: &mut Vec<Vec<String>>) {
    loop {
        if game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
            game.resume_internal_card().unwrap();
        }
        let Some(question) = game.internal_pending_choice().unwrap() else {
            break;
        };
        let InputDomain::Pending(options) = &question.domain else {
            panic!("pending hand entry ability")
        };
        let play = game
            .answer_internal_card(
                question.actor,
                question.token,
                Answer::Pending(options[0].handle),
            )
            .unwrap();
        finish(game, play, trace);
    }
}
fn position(number: &str, alias: &str) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["hand"] = json!([
        {"id":"matching","card":format!("{number}-match")}, {"id":"high","card":format!("{number}-high")}, {"id":"wrong","card":format!("{number}-wrong")}
    ]);
    initial["players"]["P1"]["zones"]["deck"] = json!(
        (0_u8..8_u8)
            .map(|i| json!({"id":format!("d{i}"),"card":"entry-plain"}))
            .collect::<Vec<_>>()
    );
    initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"entry-enemy"}]);
    if number == "CP03-006" {
        initial["players"]["P1"]["zones"]["field"] =
            json!([{"id":"source","card":"CP03-006-base"}]);
        initial["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"form","card":alias}]);
    } else {
        initial["players"]["P1"]["zones"]["hand"]
            .as_array_mut()
            .unwrap()
            .insert(0, json!({"id":"source","card":alias}));
    }
    if number == "CP03-004" {
        initial["players"]["P1"]["zones"]["field"] = json!([{"id":"material","card":"entry-aqua"}]);
    }
    initial["players"]["P1"]["zones"]["hand"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"filter","card":format!("{number}-filter")}));
    initial
}
#[track_caller]
fn run(number: &str) {
    let (selected, _) = prepared();
    let card_id = &selected.current[number].card_id;
    for (alias, _) in selected
        .current
        .iter()
        .filter(|(_, card)| &card.card_id == card_id)
    {
        let initial = position(number, alias);
        let mut trace = Vec::new();
        let mut game = build(&initial);
        if number == "CP03-006" {
            assert_eq!(
                game.internal_rule_action(
                    &json!({"do":"evolve","source":"source","evolve_card":"form","pay":{"pp":1_u8}}),
                ).unwrap().outcome, "resolved", "the declared evolution resolves"
            );
        } else {
            let play = game
                .play_internal_card("source", PlayerId { seat: 1 })
                .unwrap();
            finish(&mut game, play, &mut trace);
        }
        settle(&mut game, &mut trace);
        verify(&game, number, &trace);
    }
}

fn hand_candidates(trace: &[Vec<String>], number: &str) {
    let prefix = format!("{number}-");
    let mut candidates = trace
        .iter()
        .rev()
        .find(|cards| cards.iter().any(|card| card.starts_with(&prefix)))
        .unwrap()
        .clone();
    let mut expected = vec![format!("{number}-match")];
    if number == "CP03-004" {
        expected.push("entry-aqua".to_owned());
    }
    candidates.sort();
    expected.sort();
    assert_eq!(
        candidates, expected,
        "{number} exposes exactly its printed hand candidates"
    );
}
fn verify(game: &Game, number: &str, trace: &[Vec<String>]) {
    hand_candidates(trace, number);
    let state = game.projection(View::Referee).unwrap();
    assert!(
        state["P1"]["field"]
            .as_array()
            .unwrap()
            .contains(&json!("matching")),
        "{number} puts the chosen hand card into play"
    );
    assert!(
        state["P1"]["hand"]
            .as_array()
            .unwrap()
            .contains(&json!("high")),
        "the unchosen higher-cost control remains in hand"
    );
    assert!(
        state["P1"]["hand"]
            .as_array()
            .unwrap()
            .contains(&json!("wrong")),
        "the wrong-kind control remains in hand"
    );
    if number == "ECP02-011" {
        assert_eq!(
            state["P1"]["ex"].as_array().unwrap().len(),
            1_usize,
            "the spell creates exactly one Magic Item in EX"
        );
    }
    if number == "CP03-004" {
        assert!(
            state["P1"]["hand"]
                .as_array()
                .unwrap()
                .contains(&json!("material")),
            "the paid Aqua Force material returns to hand"
        );
    }
}

#[test]
fn ecp02_011_executes_its_printed_hand_entry_and_followup() {
    run("ECP02-011");
}

#[test]
fn cp03_004_executes_its_printed_hand_entry_and_followup() {
    run("CP03-004");
}

#[test]
fn cp03_006_executes_its_printed_hand_entry_and_followup() {
    run("CP03-006");
}
