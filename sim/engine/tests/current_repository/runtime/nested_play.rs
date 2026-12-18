use super::union_burst_batch1::{finish, pending};
use super::*;
use std::{fs::read_to_string, path::PathBuf};

struct Fixture {
    selection: SelectedEffects,
    base: WellFormedCardProgram,
}
fn fixture() -> &'static Fixture {
    static FIXTURE: OnceLock<Fixture> = OnceLock::new();
    FIXTURE.get_or_init(|| {
        let (mut snapshot, keywords, mut input) = inputs().clone();
        let base_name = "nested-merlin-base";
        if !snapshot.ends_with('\n') {
            snapshot.push('\n');
        }
        snapshot.push_str(&json!({"number":base_name,"faces":[{"name":"マーリン","card_type":"フォロワー","card_class":"ウィッチ","cost":"3","power":"3","hp":"2","traits":["魔法使い"],"text":null,"sections":[]}]}).to_string());
        snapshot.push('\n');
        input["documents"].as_array_mut().unwrap().push(json!(["nested-base.yaml",json!({"format":1_u8,"kind":"fixture_cards","cards":{base_name:{"status":"complete"}}}).to_string()]));
        let mut tree = expanded::tree().clone();
        let mut base_template = tree["cards"]["synthetic-evolution"].clone();
        base_template["abilities"][0]["evolve"]["cost"]["pp"] = json!(2_u8);
        tree["cards"] = json!({base_name:base_template});
        let base_program = lowerer().lower(&tree).unwrap().remove(base_name).unwrap();
        let mut rules: Value = serde_saphyr::from_str(&read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../authored/rules/engine/index.yaml")).unwrap()).unwrap();
        rules["input"]["snapshot_sha256"] = json!(rule_fixtures::hash(snapshot.as_bytes()));
        let selection = repository::select_with_rules(&snapshot,&keywords,&input,&rules.to_string(),).unwrap();
        Fixture { selection, base: base_program }
    })
}
fn build(initial: &Value) -> Game {
    let prepared = fixture();
    let mut game = Game::from_selected_effects(
        prepared.selection.clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "nested-real-cards",
    )
    .unwrap();
    game.load_internal_card("nested-merlin-base", &prepared.base)
        .unwrap();
    game
}
fn aliases(representative: &str) -> Vec<String> {
    let selected = &fixture().selection;
    let identity = &selected.current[representative].card_id;
    selected
        .current
        .iter()
        .filter(|(_, card)| &card.card_id == identity)
        .map(|(number, _)| number.clone())
        .collect()
}
fn position(card: &str) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["hand"] = json!([]);
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"source","card":card}]);
    initial["players"]["P1"]["zones"]["deck"] =
        json!([{"id":"drawn","card":"BP01-037"},{"id":"spare","card":"BP01-037"}]);
    initial
}

#[test]
fn galmieux_all_printings_replay_a_two_cost_omen_and_defer_its_fanfare_until_after_evolution() {
    for card in aliases("BP05-053") {
        let mut initial = position("BP05-052");
        initial["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"form","card":card}]);
        initial["players"]["P1"]["zones"]["cemetery"] =
            json!([{"id":"replayed","card":"BP05-018"}]);
        initial["players"]["P2"]["zones"]["deck"] =
            json!([{"id":"milled0","card":"BP01-037"},{"id":"milled1","card":"BP01-037"}]);
        let mut game = build(&initial);
        game.internal_rule_action(
            &json!({"do":"evolve","source":"source","evolve_card":"form","pay":{"pp":2_u8}}),
        )
        .unwrap();
        let play = pending(&mut game, &card);
        let result = resolved(finish(&mut game, play));
        let state = game.projection(View::Referee).unwrap();
        assert_eq!(state["P1"]["field"], json!(["source", "replayed"]));
        assert_eq!(state["P1"]["pp"]["current"], 8_u8);
        assert_eq!(state["P2"]["cemetery"], json!([]));
        assert!(
            result
                .progress
                .facts
                .iter()
                .any(|fact| matches!(fact, Fact::CardResolved { .. }))
        );
        let fanfare = pending(&mut game, "BP05-018");
        resolved(finish(&mut game, fanfare));
        assert_eq!(
            game.projection(View::Referee).unwrap()["P2"]["cemetery"],
            json!(["milled0", "milled1"])
        );
    }
}
