use super::exchange::{candidate, initial, lower};
use super::*;

fn observer(resource: &str, installed: bool) -> WellFormedCardProgram {
    let static_head = json!({"static":{
        "while":{"cmp":{"left":{"resource":{"who":"self","kind":resource}},"op":"ge","right":3}},
        "effects":[{"grant":{"keywords":["ward"]}}]
    }});
    let head = if installed {
        json!({"activate":{"cost":{"pp":0},"do":[{"grant":{"on":"this","abilities":[static_head]}}]}})
    } else {
        static_head
    };
    let mut tree = same_name::tree(&head, "unit-follower");
    tree["cards"]["unit-follower"]["abilities"][0]["line"] = json!(1);
    let mut entry = tree["cards"]["unit-follower"]["abilities"][0].clone();
    entry.as_object_mut().unwrap().remove("static");
    entry.as_object_mut().unwrap().remove("activate");
    entry["line"] = json!(2);
    entry["auto"] = json!({
        "on":{"moved":{"from":{"who":"self","zone":"field"},"to":"cemetery","sel":{"kind":"follower","keyword":"ward"}}},
        "do":[{"if":{"cond":{"cmp":{"left":{"resource":{"who":"self","kind":"pp"}},"op":"le","right":2}},"then":[{"life":{"who":"self","delta":1}}]}}]
    });
    tree["cards"]["unit-follower"]["abilities"]
        .as_array_mut()
        .unwrap()
        .push(entry);
    lowerer()
        .lower(&tree)
        .unwrap()
        .remove("unit-follower")
        .unwrap()
}

fn position(resource: &str, installed: bool) -> Game {
    let spell = lower(
        &candidate(
            "unit-spell",
            json!({"optional_cost":{"to_cemetery":{"sel":{"who":"self","zone":"field"},"n":1},"result":"exchange"},"optional_cost_delta":-2}),
            true,
        ),
        4,
    );
    let (snapshot, _, document) = catalog_documents(&json!("4"));
    let catalog = Arc::new(
        Catalog::from_fixture_documents(
            &snapshot,
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../authored/rules/keyword-registry.yaml"
            )),
            &[("unit.yaml".into(), document)],
        )
        .unwrap(),
    );
    let mut input = initial("unit-spell", "field", 1, 4);
    input["players"]["P1"]["leader"]["life"] = json!(10);
    let mut game = Game::new(
        catalog,
        &input,
        &Value::Null,
        &Value::Null,
        "exchange-pp-boundary",
    )
    .unwrap();
    game.load_internal_card("unit-spell", &spell).unwrap();
    let observer = observer(resource, installed);
    let ability = observer.card().abilities[0].node.id;
    game.load_internal_card("unit-follower", &observer).unwrap();
    if installed {
        resolved(
            game.activate_internal_card("m0", ability, PlayerId { seat: 1 })
                .unwrap(),
        );
        game.resume_internal_card().unwrap();
    }
    game
}

#[test]
fn exchange_rejects_live_pp_dependent_ward_before_payment_for_printed_and_installed_declarations() {
    for installed in [false, true] {
        let mut game = position("pp", installed);
        assert_eq!(
            game.projection(View::Referee).unwrap()["objects"]["m0"]["keywords"],
            json!(["守護"])
        );
        let origin = game.clone();
        let error = game
            .play_internal_card("s", PlayerId { seat: 1 })
            .unwrap_err();
        assert!(
            matches!(error,sve_engine::EngineFailure::Unsupported(reason) if reason.contains("PP-dependent"))
        );
        transactions::assert_restored(&game, &origin);
    }
}
