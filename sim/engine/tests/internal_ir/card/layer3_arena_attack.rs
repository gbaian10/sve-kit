use super::*;
use sve_engine::EngineFailure;

fn input() -> Value {
    evolution_linked_movement::tree(&[(
        "static",
        json!({"effects":[{"cannot":{
            "what":"attack","on":{"who":"all","zone":"field","kind":"follower"},
            "target":{"leaders":"all"},"if_can_attack":"follower"
        }}]}),
    )])
}

fn arena_catalog() -> Arc<Catalog> {
    let (snapshot, registry, document) = catalog_documents(&json!("1"));
    let mut rows = snapshot
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .collect::<Vec<_>>();
    let mut extra = rows
        .iter()
        .find(|row| row["number"] == "unit-follower")
        .unwrap()
        .clone();
    extra["number"] = json!("plain");
    rows.push(extra);
    let mut document: Value = serde_json::from_str(&document).unwrap();
    document["cards"]["plain"] = json!({"status":"complete"});
    Arc::new(
        Catalog::from_fixture_documents(
            &rows
                .iter()
                .map(Value::to_string)
                .collect::<Vec<_>>()
                .join("\n"),
            &registry,
            &[("unit.yaml".into(), document.to_string())],
        )
        .unwrap(),
    )
}

fn initial(active: &str, acted: bool) -> Value {
    let mut initial = setup(1, json!([]));
    initial["turn"]["active"] = json!(active);
    for side in ["P1", "P2"] {
        initial["players"][side]["zones"]["hand"] = json!([]);
        initial["players"][side]["zones"]["field"] = json!([]);
    }
    initial["players"]["P1"]["zones"]["field"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"arena","card":"unit-amulet"}));
    initial["players"][active]["zones"]["field"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"attacker","card":"unit-follower"}));
    let other = if active == "P1" { "P2" } else { "P1" };
    initial["players"][other]["zones"]["field"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"enemy","card":"plain","state":{"acted":acted}}));
    initial
}

#[test]
fn the_conditional_shape_keeps_generic_predicates_and_installed_forms_closed() {
    let generic = card(vec![ability(
        1,
        vec![node(Node::Control {
            control: Control::If {
                condition: Expr::Live(Box::new(BoolRead::LegalAttack {
                    attacker: ObjectOperand::SourceHolder {},
                    ignore_querying_clause: EffectDefinitionId(1),
                })),
                then_body: Program {
                    scope: ScopeId(2),
                    steps: vec![],
                },
                else_body: None,
            },
        })],
    )]);
    let mut game = Game::new(
        arena_catalog(),
        &initial("P1", true),
        &Value::Null,
        &Value::Null,
        "generic-attack-query",
    )
    .unwrap();
    let before = game.projection(View::Referee).unwrap();
    let error = game
        .load_internal_card("unit-follower", &generic)
        .unwrap_err();
    assert!(matches!(error, EngineFailure::Unsupported(_)));
    assert_eq!(game.projection(View::Referee).unwrap(), before);
    let mut value = evolution_linked_movement::tree(&[(
        "activate",
        json!({"cost":{"pp":0},"do":[{"apply":{
            "on":"this","until":"turn","effect":{"cannot":{"what":"attack","target":{"leaders":"all"},"if_can_attack":"follower"}}
        }}]}),
    )]);
    lowerer().lower(&value).unwrap_err();
    value = input();
    value["cards"]["unit-follower"]["abilities"][0]["static"]["effects"][0]["cannot"]["target"] =
        json!({"who":"opp","zone":"field","kind":"follower"});
    lowerer().lower(&value).unwrap_err();
}

#[test]
fn two_conditional_clauses_cannot_share_the_querying_clause_identity() {
    let mut value = input();
    let effects = value["cards"]["unit-follower"]["abilities"][0]["static"]["effects"]
        .as_array_mut()
        .unwrap();
    effects.push(effects[0].clone());
    let programs = lowerer().lower(&value).unwrap();
    let mut raw = programs["unit-follower"].card().clone();
    let Effect::Permission {
        subject:
            PermissionSubject::Objects {
                objects: Selector::Filter { predicate, .. },
            },
        ..
    } = &raw.abilities[0].node.declarations[0]
    else {
        panic!("first conditional clause");
    };
    let Expr::Live(read) = predicate.as_ref() else {
        panic!("query read");
    };
    let BoolRead::LegalAttack {
        ignore_querying_clause,
        ..
    } = read.as_ref()
    else {
        panic!("query identity");
    };
    let reused = *ignore_querying_clause;
    let Effect::Permission {
        subject: PermissionSubject::Objects { objects },
        action: ActionPattern::Attack { attacker, .. },
        ..
    } = &mut raw.abilities[0].node.declarations[1]
    else {
        panic!("second conditional clause");
    };
    for selector in [objects, attacker] {
        let Selector::Filter { predicate, .. } = selector else {
            panic!("query selector");
        };
        let Expr::Live(read) = predicate.as_mut() else {
            panic!("query read");
        };
        let BoolRead::LegalAttack {
            ignore_querying_clause,
            ..
        } = read.as_mut()
        else {
            panic!("query identity");
        };
        *ignore_querying_clause = reused;
    }
    WellFormedCardProgram::check(raw).unwrap_err();
}
