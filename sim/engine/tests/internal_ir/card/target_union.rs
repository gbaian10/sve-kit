use super::*;
use alloc::collections::BTreeMap;
use sve_engine::game::internal::{DecisionView, InputDomain};

/// Synthetic followers: `alpha` and `beta` carry one trait each, `both` carries both.
const FOLLOWERS: [(&str, &str, &str, &str); 4] = [
    ("alpha", "1", "2", "A"),
    ("beta", "2", "5", "B"),
    ("both", "2", "2", "A・B"),
    ("plain", "1", "2", ""),
];

fn catalog() -> Arc<Catalog> {
    let mut lines = vec![json!({"number":"unit-spell","faces":[{"name":"unit-spell","card_class":"ニュートラル","card_type":"スペル","cost":"1","power":"-","hp":"-","traits":[],"text":null,"sections":[]}]}).to_string()];
    let mut cards = serde_json::Map::new();
    cards.insert("unit-spell".into(), json!({"status":"complete"}));
    for (number, cost, power, traits) in FOLLOWERS {
        let traits: Vec<&str> = traits.split('・').filter(|t| !t.is_empty()).collect();
        lines.push(json!({"number":number,"faces":[{"name":number,"card_class":"ニュートラル","card_type":"フォロワー","cost":cost,"power":power,"hp":"3","traits":traits,"text":null,"sections":[]}]}).to_string());
        cards.insert(number.into(), json!({"status":"complete"}));
    }
    let registry = json!({"format":1,"kind":"keyword_registry","rule_names":{}}).to_string();
    let document = json!({"format":1,"kind":"fixture_cards","cards":cards}).to_string();
    Arc::new(
        Catalog::from_fixture_documents(
            &lines.join("\n"),
            &registry,
            &[("unit.yaml".into(), document)],
        )
        .unwrap(),
    )
}

fn spell(targets: &Value, steps: &Value) -> Value {
    let mut tree = fanfare::expanded::tree().clone();
    let mut entry = tree["cards"]["BP08-038"]["abilities"][0].clone();
    entry.as_object_mut().unwrap().remove("fanfare");
    entry["spell"] = json!({"targets":targets,"do":steps});
    let meta = tree["cards"]["BP08-038"]["meta"].clone();
    tree["cards"] = json!({"unit-spell":{"meta":meta,"abilities":[entry]}});
    tree
}

fn lower(tree: &Value) -> Result<WellFormedCardProgram, lowering::LoweringError> {
    lowerer()
        .lower_with_printed_costs(tree, &BTreeMap::from([("unit-spell".to_owned(), Nat(1))]))
        .map(|mut cards| cards.remove("unit-spell").unwrap())
}

fn loaded(program: &WellFormedCardProgram, zones: &Value) -> Game {
    let mut initial = setup(1, json!([]));
    initial["players"]["P2"]["zones"]["field"] = json!([]);
    for (seat, seat_zones) in zones.as_object().unwrap() {
        for (zone, objects) in seat_zones.as_object().unwrap() {
            initial["players"][seat]["zones"][zone] = objects.clone();
        }
    }
    let mut game = Game::new(
        catalog(),
        &initial,
        &Value::Null,
        &Value::Null,
        "target-union",
    )
    .unwrap();
    game.load_internal_card("unit-spell", program).unwrap();
    for (number, ..) in FOLLOWERS {
        game.load_internal_card(number, &card(vec![])).unwrap();
    }
    game
}

/// Sorted printed numbers offered by the first target question.
fn offered(game: &mut Game) -> (Vec<String>, DecisionView) {
    let CardPlay::Awaiting(question) = game.play_internal_card("s", PlayerId { seat: 1 }).unwrap()
    else {
        panic!("expected a target question")
    };
    let InputDomain::Targets(domain) = &question.domain else {
        panic!("expected targets")
    };
    let mut cards: Vec<String> = domain
        .members
        .iter()
        .map(|member| member.card.clone().unwrap())
        .collect();
    cards.sort();
    (cards, question)
}

fn object(id: &str, number: &str) -> Value {
    json!({"id":id,"card":number})
}

fn grouped(branches: &Value, groups: &Value) -> WellFormedCardProgram {
    lower(&spell(
        &json!([{"bind":"chosen","upto":2,"from":{"any_of":branches},"groups":groups}]),
        &json!([{"move":{"ref":"chosen","to":"hand"}}]),
    ))
    .unwrap()
}

#[test]
fn a_branch_excluding_the_source_still_feeds_groups() {
    let program = grouped(
        &json!([
            {"who":"self","zone":"cemetery","kind":"follower","trait":"A","other":true},
            {"who":"self","zone":"cemetery","kind":"follower","trait":"B"}
        ]),
        &json!([{"orig_cost_eq":1},{"orig_cost_eq":2}]),
    );
    let mut game = loaded(
        &program,
        &json!({"P1":{"cemetery":[object("a","alpha"),object("b","beta"),object("p","plain")]}}),
    );
    let (cards, _) = offered(&mut game);
    assert_eq!(cards, ["alpha", "beta"]);
}

#[test]
fn a_union_needs_two_object_branches() {
    let follower = json!({"who":"opp","zone":"field","kind":"follower"});
    for branches in [json!([follower]), json!([follower, {"leader":"opp"}])] {
        lower(&spell(
            &json!([{"bind":"chosen","n":1,"from":{"any_of":branches}}]),
            &json!([{"destroy":"chosen"}]),
        ))
        .unwrap_err();
    }
}
