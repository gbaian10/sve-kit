use super::*;

fn ordinal_tree() -> Value {
    let mut tree = equipment_played::tree(
        &json!({"auto":{
            "on":{"played":{"who":"self","sel":{"kind":"spell","where":{"cmp":{
                "left":{"history_count":{"window":"this_turn","event":"played","who":"self","sel":{"kind":"spell"}}},
                "op":"eq","right":3
            }}}}},
            "do":[{"life":{"who":"self","delta":1}}]
        }}),
        "unit-amulet",
    );
    tree["cards"]["unit-amulet"]["abilities"][0]["line"] = json!(1);
    tree
}

fn catalog_with_leaf() -> Arc<Catalog> {
    let (mut snapshot, keywords, document) = catalog_documents(&json!("1"));
    let mut row: Value = snapshot
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|row| row["number"] == "unit-spell")
        .unwrap();
    row["number"] = json!("leaf");
    row["faces"][0]["name"] = json!("leaf");
    snapshot.push('\n');
    snapshot.push_str(&row.to_string());
    let mut document: Value = serde_json::from_str(&document).unwrap();
    document["cards"]["leaf"] = document["cards"]["unit-spell"].clone();
    Arc::new(
        Catalog::from_fixture_documents(
            &snapshot,
            &keywords,
            &[("unit.yaml".into(), document.to_string())],
        )
        .unwrap(),
    )
}

fn checks(game: &mut Game) {
    while game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
        game.resume_internal_card().unwrap();
    }
}

fn nested_board() -> (Game, AbilityId) {
    use alloc::collections::BTreeMap;
    let mut tree = ordinal_tree();
    let extra = equipment_played::tree(
        &json!({"line":2,"activate":{"cost":{"pp":0},"do":[{
            "life":{"who":"self","delta":{"history_count":{"window":"this_turn","event":"played","who":"self","sel":{"kind":"spell"}}}}
        }]}}),
        "unit-amulet",
    );
    tree["cards"]["unit-amulet"]["abilities"]
        .as_array_mut()
        .unwrap()
        .push(extra["cards"]["unit-amulet"]["abilities"][0].clone());
    let observer = lowerer()
        .lower(&tree)
        .unwrap()
        .remove("unit-amulet")
        .unwrap();
    let reader = observer
        .card()
        .abilities
        .iter()
        .find(|a| a.node.kind == AbilityKind::Activated)
        .unwrap()
        .node
        .id;
    let parent_tree = equipment_played::tree(
        &json!({"spell":{
            "targets":[{"bind":"child","from":{"who":"self","zone":"cemetery","kind":"spell","name":"leaf"},"n":1}],
            "do":[{"play_card":{"ref":"child","cost":0}}]
        }}),
        "unit-spell",
    );
    let parent = lowerer()
        .lower_with_printed_costs(
            &parent_tree,
            &BTreeMap::from([("unit-spell".into(), Nat(1))]),
        )
        .unwrap()
        .remove("unit-spell")
        .unwrap();
    let leaf_tree = equipment_played::tree(&json!({"spell":{"do":[]}}), "leaf");
    let leaf = lowerer()
        .lower_with_printed_costs(&leaf_tree, &BTreeMap::from([("leaf".into(), Nat(1))]))
        .unwrap()
        .remove("leaf")
        .unwrap();
    let mut initial = setup(1, json!([]));
    initial["players"]["P1"]["leader"]["life"] = json!(10);
    initial["players"]["P1"]["pp"] = json!({"current":10,"max":10});
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"watcher","card":"unit-amulet"}]);
    initial["players"]["P1"]["zones"]["hand"] = json!([
        {"id":"first","card":"leaf"},{"id":"second","card":"leaf"},{"id":"parent","card":"unit-spell"}
    ]);
    let mut game = Game::new(
        catalog_with_leaf(),
        &initial,
        &Value::Null,
        &Value::Null,
        "ordinal-nested",
    )
    .unwrap();
    game.load_internal_card("unit-amulet", &observer).unwrap();
    game.load_internal_card("unit-spell", &parent).unwrap();
    game.load_internal_card("leaf", &leaf).unwrap();
    game.load_internal_card("unit-follower", &card(vec![]))
        .unwrap();
    (game, reader)
}

#[test]
fn the_third_play_stays_pending_after_its_body_plays_a_fourth_spell() {
    use sve_engine::game::internal::InputDomain;
    let (mut game, reader) = nested_board();
    for id in ["first", "second"] {
        resolved(game.play_internal_card(id, PlayerId { seat: 1 }).unwrap());
        checks(&mut game);
        assert!(game.internal_pending_choice().unwrap().is_none());
    }
    let CardPlay::Awaiting(target) = game
        .play_internal_card("parent", PlayerId { seat: 1 })
        .unwrap()
    else {
        panic!("child target");
    };
    resolved(
        game.answer_internal_card(target.actor, target.token, Answer::Targets(vec![0]))
            .unwrap(),
    );
    checks(&mut game);
    let pending = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &pending.domain else {
        panic!("ordinal pending");
    };
    assert_eq!(options.len(), 1);
    resolved(
        game.answer_internal_card(
            pending.actor,
            pending.token,
            Answer::Pending(options[0].handle),
        )
        .unwrap(),
    );
    checks(&mut game);
    assert_eq!(
        game.projection(View::Referee).unwrap()["P1"]["leader"]["life"],
        11
    );
    assert!(game.internal_pending_choice().unwrap().is_none());
    resolved(
        game.activate_internal_card("watcher", reader, PlayerId { seat: 1 })
            .unwrap(),
    );
    assert_eq!(
        game.projection(View::Referee).unwrap()["P1"]["leader"]["life"],
        15
    );
    assert_eq!(
        game.projection(View::Referee).unwrap()["P1"]["pp"]["current"],
        7
    );
}

#[test]
fn ordinal_conditions_keep_zero_other_players_and_other_history_events_closed() {
    let valid = ordinal_tree();
    let base = "/cards/unit-amulet/abilities/0/auto/on/played/sel/where/cmp";
    for (suffix, value) in [
        ("/right", json!(0)),
        ("/left/history_count/who", json!("opp")),
        ("/left/history_count/event", json!("evolved")),
        ("/op", json!("ge")),
    ] {
        let mut candidate = valid.clone();
        *candidate.pointer_mut(&format!("{base}{suffix}")).unwrap() = value;
        lowerer().lower(&candidate).unwrap_err();
    }
    let programs = lowerer().lower(&valid).unwrap();
    let mut raw = programs["unit-amulet"].card().clone();
    let TriggerCondition::Event {
        pattern: EventPattern::Play { predicate, .. },
    } = &mut raw.abilities[0].node.trigger.as_mut().unwrap().on
    else {
        panic!("play trigger");
    };
    let Expr::Compute(outer) = predicate else {
        panic!("guard");
    };
    let Predicate::And { predicates } = outer.as_mut() else {
        panic!("guard conjunction");
    };
    let Expr::Compute(guard) = &mut predicates[1] else {
        panic!("history guard");
    };
    let Predicate::CompareNat { right, .. } = guard.as_mut() else {
        panic!("ordinal");
    };
    *right = Expr::Literal(Nat(0));
    let rejected = WellFormedCardProgram::check(raw).map_or(true, |program| {
        game(1, 0)
            .load_internal_card("unit-amulet", &program)
            .is_err()
    });
    assert!(rejected);
}
