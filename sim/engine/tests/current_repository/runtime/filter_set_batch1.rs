use super::*;
use alloc::collections::BTreeMap;
use std::{fs::read_to_string, path::PathBuf};

#[expect(
    clippy::too_many_lines,
    reason = "One cached fixture lists the external class, trait and cost counterexamples together."
)]
fn prepared() -> &'static (SelectedEffects, BTreeMap<String, WellFormedCardProgram>) {
    static READY: OnceLock<(SelectedEffects, BTreeMap<String, WellFormedCardProgram>)> =
        OnceLock::new();
    READY.get_or_init(|| {
        let (mut snapshot, keywords, mut input) = inputs().clone();
        let mut programs = BTreeMap::new();
        let mut profiles = vec![
            (
                "set-machine".to_owned(),
                "外部機械".to_owned(),
                "ニュートラル".to_owned(),
                "フォロワー".to_owned(),
                vec!["機械".to_owned()],
                "2",
                "2",
                "6",
            ),
            (
                "set-needle".into(),
                "撃針の看守".into(),
                "ロイヤル".into(),
                "フォロワー".into(),
                vec!["機械".into()],
                "2",
                "2",
                "5",
            ),
            (
                "set-royal".into(),
                "外部兵士".into(),
                "ロイヤル".into(),
                "フォロワー".into(),
                vec!["兵士".into()],
                "0",
                "1",
                "5",
            ),
            (
                "set-elf".into(),
                "外部妖精".into(),
                "エルフ".into(),
                "フォロワー".into(),
                vec!["妖精".into()],
                "0",
                "1",
                "5",
            ),
            (
                "set-uma".into(),
                "外部ウマ娘".into(),
                "ドラゴン".into(),
                "フォロワー".into(),
                vec!["ウマ娘".into()],
                "0",
                "1",
                "5",
            ),
            (
                "set-idol".into(),
                "外部デレマス".into(),
                "エルフ".into(),
                "フォロワー".into(),
                vec!["デレマス".into()],
                "0",
                "1",
                "5",
            ),
            (
                "set-prison".into(),
                "外部八獄".into(),
                "エルフ".into(),
                "フォロワー".into(),
                vec!["八獄".into()],
                "0",
                "1",
                "5",
            ),
            (
                "set-omen".into(),
                "外部ナイトメア絶傑".into(),
                "ナイトメア".into(),
                "フォロワー".into(),
                vec!["絶傑".into()],
                "0",
                "1",
                "5",
            ),
            (
                "set-neutral-omen".into(),
                "外部ニュートラル絶傑".into(),
                "ニュートラル".into(),
                "フォロワー".into(),
                vec!["絶傑".into()],
                "0",
                "1",
                "5",
            ),
            (
                "set-first".into(),
                "ファースト・ワン".into(),
                "ナイトメア".into(),
                "スペル".into(),
                vec![],
                "0",
                "-",
                "-",
            ),
            (
                "set-galmieux".into(),
                "侮蔑の絶傑・ガルミーユ".into(),
                "ドラゴン".into(),
                "フォロワー".into(),
                vec![],
                "0",
                "1",
                "5",
            ),
            (
                "set-cheap".into(),
                "外部１コスト".into(),
                "ニュートラル".into(),
                "フォロワー".into(),
                vec![],
                "1",
                "1",
                "5",
            ),
            (
                "set-expensive".into(),
                "外部２コスト".into(),
                "ニュートラル".into(),
                "フォロワー".into(),
                vec![],
                "2",
                "1",
                "5",
            ),
            (
                "set-amulet".into(),
                "外部護符".into(),
                "ニュートラル".into(),
                "アミュレット".into(),
                vec![],
                "1",
                "-",
                "-",
            ),
            (
                "producer".into(),
                "外部入場producer".into(),
                "ニュートラル".into(),
                "フォロワー".into(),
                vec![],
                "0",
                "1",
                "1",
            ),
        ];
        for form in ["BP07-070", "BP19-002", "BP20-075", "CP01-041", "ECP02-002"] {
            let row = snapshot
                .lines()
                .map(|line| serde_json::from_str::<Value>(line).unwrap())
                .find(|row| row["number"] == form)
                .unwrap();
            let face = &row["faces"][0];
            let number = format!("set-base-{form}");
            let traits = face["traits"]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_str().unwrap().to_owned())
                .collect();
            profiles.push((
                number.clone(),
                face["name"].as_str().unwrap().into(),
                face["card_class"].as_str().unwrap().into(),
                "フォロワー".into(),
                traits,
                "0",
                "1",
                "1",
            ));
            let mut tree = expanded::tree().clone();
            let evolution = tree["cards"]["synthetic-evolution"].clone();
            tree["cards"] = json!({});
            tree["cards"][&number] = evolution;
            programs.insert(
                number.clone(),
                lowerer().lower(&tree).unwrap().remove(&number).unwrap(),
            );
        }
        for (number, name, class, kind, traits, cost, power, hp) in profiles {
            let row = json!({"number":number,"faces":[{
                "name":name, "card_class":class, "card_type":kind, "traits":traits,
                "cost":cost, "power":power, "hp":hp, "text":null, "sections":[]
            }]});
            snapshot.push_str(&row.to_string());
            snapshot.push('\n');
            let mut document = json!({"format":1_u8,"kind":"fixture_cards","cards":{}});
            document["cards"][&number] = json!({"status":"complete"});
            input["documents"]
                .as_array_mut()
                .unwrap()
                .push(json!([format!("{number}.yaml"), document.to_string()]));
            programs.entry(number).or_insert_with(|| {
                WellFormedCardProgram::check(CardProgram {
                    abilities: vec![],
                    card_play_costs: vec![],
                })
                .unwrap()
            });
        }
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
        (selected, programs)
    })
}
fn fixture(initial: &Value) -> Game {
    let (selected, programs) = prepared();
    let mut game = Game::from_selected_effects(
        selected.clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "set-batch",
    )
    .unwrap();
    for (number, program) in programs {
        if number != "producer" {
            game.load_internal_card(number, program).unwrap();
        }
    }
    game
}
fn choose(game: &mut Game, play: CardPlay, card: &str) -> CardPlay {
    let CardPlay::Awaiting(question) = play else {
        panic!("objects")
    };
    let (InputDomain::Targets(domain) | InputDomain::CostMaterials(domain)) = &question.domain
    else {
        panic!("objects domain")
    };
    let handle = domain
        .members
        .iter()
        .find(|member| member.card.as_deref() == Some(card))
        .unwrap()
        .handle;
    let answer = if matches!(question.domain, InputDomain::CostMaterials(_)) {
        Answer::CostMaterials(vec![handle])
    } else {
        Answer::Targets(vec![handle])
    };
    game.answer_internal_card(question.actor, question.token, answer)
        .unwrap()
}
fn cheap_buff(number: &str) {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":number}]);
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"cheap","card":"set-cheap","state":{"cost":9_u8}},{"id":"expensive","card":"set-expensive","state":{"cost":1_u8}},{"id":"amulet","card":"set-amulet"}]);
    initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"BP04-117"}]);
    let mut game = fixture(&initial);
    let play = game
        .play_internal_card("source", PlayerId { seat: 1 })
        .unwrap();
    resolved(choose(&mut game, play, "BP04-117"));
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(
        state["objects"]["enemy"]["damage"], 3_u8,
        "the declared enemy takes three damage"
    );
    assert_eq!(
        state["objects"]["cheap"]["power"], 2_u8,
        "printed one cost qualifies despite a changed effective cost"
    );
    assert_eq!(
        state["objects"]["expensive"]["power"], 1_u8,
        "printed two cost does not qualify despite a changed effective cost"
    );
    assert_eq!(
        state["P1"]["field"],
        json!(["cheap", "expensive", "amulet"]),
        "the amulet is not a follower recipient"
    );
}
#[test]
fn cp02_085_damages_its_target_and_buffs_only_original_cost_one_or_less_allies() {
    cheap_buff("CP02-085");
}
#[test]
fn pr_149_damages_its_target_and_buffs_only_original_cost_one_or_less_allies() {
    cheap_buff("PR-149");
}
