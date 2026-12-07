use super::*;
use crate::catalog::Catalog;
use crate::game::{Game, ObjectState};
use crate::ir::{CardProgram, WellFormedCardProgram};
use serde_json::{Value, json};

fn card(id: &str) -> Object {
    Object {
        id: id.into(),
        card: "unit".into(),
        printing_slot: None,
        owner: "P1".into(),
        controller: "P1".into(),
        zone: "field".into(),
        generation: 0,
        state: ObjectState::new(0, 1, 1).unwrap(),
        copied_characteristics: None,
    }
}

#[test]
fn providers_keep_their_original_order_while_new_objects_receive_later_numbers() {
    let mut table = ObjectTable::default();
    assert!(table.insert(card("z")));
    assert!(table.insert(card("m")));
    let mut numbers = ObjectNumbers::default();
    let mut next = 0;
    numbers.assign(&table, &mut next).unwrap();
    let provider = ObjectIdentities::Ordered(table.order());
    assert!(table.insert(card("a")));
    numbers.assign(&table, &mut next).unwrap();

    let stable = ObjectIdentities::Numbered(numbers);
    assert_eq!(stable.number("m"), Some(ObjectId(0)));
    assert_eq!(stable.number("z"), Some(ObjectId(1)));
    assert_eq!(stable.number("a"), Some(ObjectId(2)));
    assert_eq!(provider.number("m"), Some(ObjectId(1)));
    assert_eq!(provider.number("a"), None);
    assert_eq!(provider.get(ObjectId(2)), Some("z"));
    assert_eq!(table.keys().collect::<Vec<_>>(), ["a", "m", "z"]);

    let mut visited = Vec::new();
    table.update_where(|_| true, |object| visited.push(object.id.clone()));
    assert_eq!(visited, ["a", "m", "z"]);
    let encoded = serde_json::to_string(&table).unwrap();
    let restored: ObjectTable = serde_json::from_str(&encoded).unwrap();
    assert_eq!(serde_json::to_string(&restored).unwrap(), encoded);
    assert_eq!(stable.object(&restored, ObjectId(1)).unwrap().id, "z");
}

#[test]
fn old_scopes_cannot_resolve_another_object_in_a_rolled_back_slot() {
    let mut table = ObjectTable::default();
    assert!(table.insert(card("source")));
    let mut numbers = ObjectNumbers::default();
    let mut next = 0;
    numbers.assign(&table, &mut next).unwrap();
    let checkpoint = (table.clone(), numbers.clone(), next);

    assert!(table.insert(card("transient")));
    numbers.assign(&table, &mut next).unwrap();
    let old_scope = ObjectIdentities::Numbered(numbers);
    let transient = old_scope.number("transient").unwrap();
    (table, numbers, next) = checkpoint;
    assert!(old_scope.object(&table, transient).is_none());

    assert!(table.insert(card("replacement")));
    numbers.assign(&table, &mut next).unwrap();
    let current_scope = ObjectIdentities::Numbered(numbers);
    assert_eq!(current_scope.number("replacement"), Some(transient));
    assert!(old_scope.object(&table, transient).is_none());
    assert_eq!(old_scope.get(transient), Some("transient"));

    assert!(table.insert(card("transient")));
    let object = table.get_mut("transient").unwrap();
    object.zone = "void".into();
    object.generation = 1;
    assert_eq!(old_scope.object(&table, transient).unwrap().zone, "void");
    assert_eq!(old_scope.object(&table, transient).unwrap().generation, 1);
}

#[test]
fn sibling_writes_and_appends_leave_the_parent_and_each_other_intact() {
    let mut parent = ObjectTable::default();
    for index in 0_u8..18 {
        assert!(parent.insert(card(&format!("card-{index}"))));
    }
    let mut first = parent.clone();
    let mut second = parent.clone();

    first.get_mut("card-17").unwrap().generation = 3;
    assert!(first.insert(card("first")));
    second.get_mut("card-17").unwrap().generation = 5;
    second.get_mut("card-0").unwrap().generation = 2;
    assert!(second.insert(card("second")));

    assert_eq!(parent.get("card-17").unwrap().generation, 0);
    assert_eq!(first.get("card-17").unwrap().generation, 3);
    assert_eq!(second.get("card-17").unwrap().generation, 5);
    assert_eq!(first.get("card-0").unwrap().generation, 0);
    assert_eq!(second.get("card-0").unwrap().generation, 2);
    assert!(first.get("second").is_none());
    assert!(second.get("first").is_none());
    assert!(parent.get("first").is_none());
    assert!(parent.get("second").is_none());
}

#[test]
fn allocation_respects_saved_number_limits_and_existing_physical_ids() {
    let mut table = ObjectTable::default();
    assert!(table.insert(card("new-1")));
    let mut next_physical = 1;
    assert_eq!(table.allocate_id(&mut next_physical).unwrap(), "new-2");
    assert_eq!(next_physical, 3);

    next_physical = u64::MAX;
    let last = table.allocate_id(&mut next_physical).unwrap();
    assert_eq!(last, format!("new-{}", u64::MAX));
    assert!(table.insert(card(&last)));
    table.allocate_id(&mut next_physical).unwrap_err();

    let saved = serde_json::json!({"new-1": u64::MAX - 1});
    let mut numbers: ObjectNumbers = serde_json::from_value(saved.clone()).unwrap();
    assert_eq!(numbers.object(&table, u64::MAX - 1).unwrap().id, "new-1");
    let mut next_ir = u64::MAX;
    assert!(numbers.assign(&table, &mut next_ir).is_err());
    assert_eq!(next_ir, u64::MAX);
    assert_eq!(serde_json::to_value(numbers).unwrap(), saved);
}

#[test]
fn admission_proofs_follow_writes_appends_and_branches() {
    let definitions = RuntimeCards::default();
    let mut table = ObjectTable::default();
    for index in 0_u8..10 {
        assert!(table.insert(card(&format!("card-{index}"))));
    }
    let fixtures = |objects: &ObjectTable| -> Vec<String> {
        objects
            .unproven_fixtures(&definitions)
            .map(|object| object.id.clone())
            .collect()
    };
    assert_eq!(fixtures(&table), Vec::<String>::new());
    // Nothing is loaded, so every object needs the full ability source check.
    assert_eq!(table.unproven_sources(&definitions).count(), 10);

    table
        .get_mut("card-2")
        .unwrap()
        .state
        .set_resource_links("出走", vec!["card-3".into()]);
    assert_eq!(fixtures(&table), ["card-2"]);
    let branch = table.clone();

    table
        .get_mut("card-9")
        .unwrap()
        .state
        .set_resource_links("憑依", vec!["card-8".into()]);
    assert_eq!(fixtures(&table), ["card-2", "card-9"]);

    let mut keyworded = card("card-10");
    keyworded.state =
        serde_json::from_value(serde_json::json!({"face": 0_u64, "keywords": ["rush"]})).unwrap();
    assert!(table.insert(keyworded));
    table
        .get_mut("card-2")
        .unwrap()
        .state
        .set_resource_links("出走", vec![]);
    assert_eq!(fixtures(&table), ["card-9", "card-10"]);
    assert_eq!(fixtures(&branch), ["card-2"]);
    assert_eq!(table.unproven_sources(&definitions).count(), 11);
}

fn fixture_game() -> Game {
    let snapshot = json!({"number":"unit","faces":[{"name":"Unit","card_class":"ニュートラル","card_type":"フォロワー","cost":"1","power":"1","hp":"1","traits":[],"text":null,"sections":[]}]}).to_string();
    let registry = json!({"format":1_u8,"kind":"keyword_registry","rule_names":{}}).to_string();
    let document =
        json!({"format":1_u8,"kind":"fixture_cards","cards":{"unit":{"status":"complete"}}})
            .to_string();
    let catalog = Arc::new(
        Catalog::from_fixture_documents(&snapshot, &registry, &[("unit.yaml".into(), document)])
            .unwrap(),
    );
    let position = json!({
        "history":"none",
        "turn":{"active":"P1","first_player":"P1","phase":"main"},
        "players":{"P1":{"zones":{"field":[{"id":"source","card":"unit"}]}}}
    });
    Game::new(catalog, &position, &Value::Null, &Value::Null, "page-proof").unwrap()
}

fn admit_fixture_card(game: &mut Game) {
    let program = WellFormedCardProgram::check(CardProgram {
        abilities: vec![],
        card_play_costs: vec![],
    })
    .unwrap();
    game.load_internal_card("unit", &program).unwrap();
}

#[test]
fn a_shared_page_rechecks_sources_after_admission() {
    let mut game = fixture_game();
    let shared = game.state.objects.clone();
    let unloaded = game.card_runtime.definitions().clone();
    assert_eq!(shared.unproven_sources(&unloaded).count(), 1);

    admit_fixture_card(&mut game);
    assert_eq!(
        shared
            .unproven_sources(game.card_runtime.definitions())
            .count(),
        0
    );
    assert_eq!(shared.unproven_sources(&unloaded).count(), 1);
}

#[test]
fn loaded_fixture_validation_reports_a_missing_embedded_object_id() {
    let mut saved = serde_json::to_value(fixture_game()).unwrap();
    saved["state"]["objects"]["source"]["id"] = json!("missing");
    let mut game: Game = serde_json::from_value(saved).unwrap();
    admit_fixture_card(&mut game);

    assert_eq!(
        game.check_internal_fixture().unwrap_err().to_string(),
        invalid("unknown object: missing").to_string()
    );
}

#[test]
fn a_token_created_again_after_rollback_reports_its_own_facts() {
    let snapshot = [
        json!({"number":"unit","faces":[{"name":"Unit","card_class":"ニュートラル","card_type":"フォロワー","cost":"1","power":"1","hp":"1","traits":[],"text":null,"sections":[]}]}),
        json!({"number":"spell","faces":[{"name":"Spell","card_class":"ニュートラル","card_type":"スペル","cost":"1","power":"-","hp":"-","traits":[],"text":null,"sections":[]}]}),
    ]
    .map(|card| card.to_string())
    .join("\n");
    let registry = json!({"format":1_u8,"kind":"keyword_registry","rule_names":{}}).to_string();
    let document = json!({"format":1_u8,"kind":"fixture_cards","cards":{"unit":{"status":"complete"},"spell":{"status":"complete"}}}).to_string();
    let catalog = Arc::new(
        Catalog::from_fixture_documents(&snapshot, &registry, &[("cards.yaml".into(), document)])
            .unwrap(),
    );
    let position = json!({
        "history":"none",
        "turn":{"active":"P1","first_player":"P1","phase":"main"},
        "players":{"P1":{"zones":{"field":[{"id":"source","card":"unit"}]}}}
    });
    let mut game = Game::new(catalog, &position, &Value::Null, &Value::Null, "rollback").unwrap();
    let parent = game.clone();

    // Search branches roll back and create their own tokens under the same identity.
    let follower = game.new_token_object("unit", 0, "P1").unwrap();
    assert_eq!(game.object_type(&follower).unwrap(), "フォロワー");
    game = parent;
    let spell = game.new_token_object("spell", 0, "P1").unwrap();
    assert_eq!(spell, follower);
    assert_eq!(game.object_type(&spell).unwrap(), "スペル");
}
