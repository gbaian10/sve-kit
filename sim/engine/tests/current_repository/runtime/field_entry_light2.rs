use super::*;
use alloc::collections::BTreeMap;
use sve_engine::game::internal::SearchAnswer;

const SOURCES: [&str; 2] = ["BP19-096", "BP19-097"];

fn prepared() -> &'static (SelectedEffects, BTreeMap<String, WellFormedCardProgram>) {
    static PREPARED: OnceLock<(SelectedEffects, BTreeMap<String, WellFormedCardProgram>)> =
        OnceLock::new();
    PREPARED.get_or_init(|| {
        let (mut snapshot, keywords, mut input) = inputs().clone();
        let original = snapshot
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .find(|row| row["number"] == "BP19-097")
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
                "entry-look-amulet".to_owned(),
                face("look amulet", "アミュレット", 5, "ビショップ", &[]),
            ),
            (
                "entry-unu".to_owned(),
                face("翼天の執行者・ウヌエル", "フォロワー", 7, "ビショップ", &[]),
            ),
        ];
        let mut tree = expanded::tree().clone();
        let template = tree["cards"]["synthetic-evolution"].clone();
        tree["cards"] = json!({});
        for number in SOURCES {
            controls.push((
                format!("{number}-match"),
                face("entry match", "アミュレット", 1, "ニュートラル", &[]),
            ));
            controls.push((
                format!("{number}-high"),
                face("over cost", "アミュレット", 2, "ニュートラル", &[]),
            ));
            controls.push((
                format!("{number}-wrong"),
                face("entry match", "フォロワー", 1, "ニュートラル", &[]),
            ));
        }
        let base_name = original["faces"][0]["name"].as_str().unwrap();
        controls.push((
            "BP19-097-base".to_owned(),
            face(base_name, "フォロワー", 1, "ニュートラル", &[]),
        ));
        tree["cards"]["BP19-097-base"] = template.clone();
        let producer = "entry-doom";
        controls.push((
            producer.to_owned(),
            face(producer, "アミュレット", 1, "ニュートラル", &[]),
        ));
        let steps = json!([{"destroy":{"ref":{"who":"self","zone":"field","kind":"follower"}}}]);
        let mut ability = template["abilities"][0].clone();
        ability.as_object_mut().unwrap().remove("evolve");
        ability["activate"] = json!({"cost":{"pp":0_u8},"do":steps});
        tree["cards"][producer] = json!({"meta":template["meta"],"abilities":[ability]});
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
        "hand-entry-light2",
    )
    .unwrap();
    let empty = WellFormedCardProgram::check(CardProgram {
        abilities: vec![],
        card_play_costs: vec![],
    })
    .unwrap();
    for number in [
        "entry-plain",
        "entry-enemy",
        "entry-look-amulet",
        "entry-unu",
    ] {
        game.load_internal_card(number, &empty).unwrap();
    }
    game.load_internal_card("entry-doom", &programs["entry-doom"])
        .unwrap();
    for number in SOURCES {
        for suffix in ["match", "high", "wrong"] {
            game.load_internal_card(&format!("{number}-{suffix}"), &empty)
                .unwrap();
        }
    }
    game.load_internal_card("BP19-097-base", &programs["BP19-097-base"])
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
            InputDomain::Search(domain) => Answer::Search(SearchAnswer::Ungrouped(
                domain
                    .cards
                    .iter()
                    .take(usize::try_from(domain.cardinality.maximum.unwrap().0).unwrap())
                    .map(|m| m.handle)
                    .collect(),
            )),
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
                Answer::Pending(
                    options
                        .iter()
                        .min_by_key(|option| option.line)
                        .unwrap()
                        .handle,
                ),
            )
            .unwrap();
        finish(game, play, trace);
    }
}
fn position(number: &str, alias: &str) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["leader"]["life"] = json!(10_u8);
    initial["players"]["P1"]["zones"]["hand"] = json!([
        {"id":"matching","card":format!("{number}-match")}, {"id":"high","card":format!("{number}-high")}, {"id":"wrong","card":format!("{number}-wrong")}
    ]);
    initial["players"]["P1"]["zones"]["deck"] = json!(
        (0_u8..8_u8)
            .map(|i| json!({"id":format!("d{i}"),"card":"entry-plain"}))
            .collect::<Vec<_>>()
    );
    if number == "BP19-097" {
        initial["players"]["P1"]["zones"]["deck"]
            .as_array_mut()
            .unwrap()
            .splice(
                0..2,
                [
                    json!({"id":"look-amulet","card":"entry-look-amulet"}),
                    json!({"id":"look-name","card":"entry-unu"}),
                ],
            );
    }
    initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"entry-enemy"}]);
    let source = if number == "BP19-097" {
        initial["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"form","card":alias}]);
        "BP19-097-base"
    } else {
        alias
    };
    initial["players"]["P1"]["zones"]["field"] = json!([
        {"id":"source","card":source}, {"id":"producer","card":"entry-doom"}
    ]);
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
        if number == "BP19-097" {
            let pay = json!({"pp":1_u8});
            assert_eq!(
                game.internal_rule_action(
                    &json!({"do":"evolve","source":"source","evolve_card":"form","pay":pay}),
                )
                .unwrap()
                .outcome,
                "resolved",
                "the declared evolution resolves"
            );
        }
        settle(&mut game, &mut trace);
        let id = prepared().1["entry-doom"].card().abilities[0].node.id;
        let play = game
            .activate_internal_card("producer", id, PlayerId { seat: 1 })
            .unwrap();
        finish(&mut game, play, &mut trace);
        settle(&mut game, &mut trace);
        verify(&game, number, &trace);
    }
}

fn hand_candidates(trace: &[Vec<String>], number: &str) {
    let matching = format!("{number}-match");
    let candidates = trace
        .iter()
        .rev()
        .find(|cards| cards.contains(&matching))
        .unwrap();
    assert_eq!(
        *candidates,
        [matching],
        "{number} exposes exactly its printed hand candidates"
    );
}
fn verify_discovery(state: &Value, number: &str, trace: &[Vec<String>]) {
    if number == "BP19-097" {
        let mut candidates = trace
            .iter()
            .find(|cards| cards.contains(&"entry-unu".to_owned()))
            .unwrap()
            .clone();
        candidates.sort();
        assert_eq!(
            candidates,
            vec!["entry-look-amulet", "entry-unu"],
            "Look offers both branches and excludes unrelated spells"
        );
        assert!(
            state["P1"]["hand"]
                .as_array()
                .unwrap()
                .contains(&json!("look-amulet")),
            "the selected Look amulet reaches the hand"
        );
    }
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
    verify_discovery(&state, number, trace);
}

#[test]
fn bp19_096_executes_its_printed_hand_entry_and_followup() {
    run("BP19-096");
}

#[test]
fn bp19_097_executes_its_printed_hand_entry_and_followup() {
    run("BP19-097");
}
