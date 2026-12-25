use super::union_burst_batch1::{finish, pending};
use super::*;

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
        let selection = repository::selection_with_rules_from(&snapshot, &keywords, &input);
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

#[test]
fn merlin_only_declares_the_spell_target_when_its_adjusted_cost_is_payable() {
    for (taxed, remaining, discounted) in [
        (false, 0_u8, false),
        (true, 1, false),
        (true, 0, true),
        (true, 0, false),
    ] {
        let mut initial = position("EBD02-004");
        let discount_setup = if discounted {
            initial["players"]["P1"]["zones"]["hand"] =
                json!([{"id":"miroro","card":"BP18-016"}]);
            3_u8
        } else {
            0
        };
        initial["players"]["P1"]["pp"]["current"] = json!(2 + remaining + discount_setup);
        initial["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"form","card":"BP01-053"}]);
        initial["players"]["P1"]["zones"]["cemetery"] =
            json!([{"id":"spell","card":"BP01-071"}]);
        initial["players"]["P2"]["zones"]["field"] = if taxed {
            json!([{"id":"lurenai","card":"BP05-070"}])
        } else {
            json!([{"id":"fighter","card":"BP01-173"}])
        };
        let mut game = game(&initial);
        if discounted {
            assert!(matches!(
                game.play_internal_card("miroro", actor()).unwrap(),
                CardPlay::Entered(_)
            ));
            resolved(pending(&mut game, "BP18-016"));
            finish_checks(&mut game);
        }
        game.internal_rule_action(
            &json!({"do":"evolve","source":"source","evolve_card":"form","pay":{"pp":2_u8}}),
        )
        .unwrap();
        let selection = question(pending(&mut game, "BP01-053"));
        let InputDomain::Targets(domain) = &selection.domain else {
            panic!("Merlin chooses a spell from the cemetery");
        };
        assert_eq!(domain.members.len(), 1);
        assert_eq!(domain.members[0].card.as_deref(), Some("BP01-071"));
        let child = game
            .answer_internal_card(selection.actor, selection.token, Answer::Targets(vec![domain.members[0].handle]))
            .unwrap();
        let payable = !taxed || remaining > 0 || discounted;
        let result = if payable {
            let targets = question(child);
            let InputDomain::Targets(spell_targets) = &targets.domain else {
                panic!("Wind Blast declares its target after Merlin chooses it");
            };
            assert_eq!(spell_targets.members.len(), 1);
            resolved(game.answer_internal_card(
                targets.actor,
                targets.token,
                    Answer::Targets(vec![spell_targets.members[0].handle]),
            ).unwrap())
        } else {
            resolved(child)
        };
        assert_eq!(result.progress.facts.iter().any(|fact| matches!(fact, Fact::CardResolved { .. })), payable);
        let after = game.projection(View::Referee).unwrap();
        assert_eq!(after["P1"]["pp"]["current"], 0_u8);
        assert_eq!(after["P1"]["cemetery"], json!(["spell"]));
    }
}
