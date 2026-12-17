use super::*;
use sve_engine::game::player::Viewer;
use sve_engine::game::player::observation::{InstalledChange, NumberChange};

fn own_costs(changes: Vec<CostChange>) -> WellFormedCardProgram {
    let source = source("unit-follower");
    WellFormedCardProgram::check(CardProgram {
        abilities: vec![],
        card_play_costs: vec![Located {
            source: source.clone(),
            node: FacePlayCost {
                additional: None,
                exchange: None,
                face: FaceId("0".into()),
                modifiers: changes
                    .into_iter()
                    .map(|change| Located {
                        source: source.clone(),
                        node: PlayCostModifier {
                            condition: None,
                            change,
                        },
                    })
                    .collect(),
            },
        }],
    })
    .unwrap()
}

#[test]
fn set_then_independent_deltas_pay_four_and_negative_raw_never_restores_pp() {
    let program = own_costs(vec![
        CostChange::Delta {
            amount: Expr::Literal(Int(-2)),
        },
        CostChange::Set {
            amount: Expr::Literal(Int(7)),
        },
        CostChange::Delta {
            amount: Expr::Literal(Int(-1)),
        },
    ]);
    let mut initial = setup(1, json!([]));
    initial["players"]["P1"]["pp"] = json!({"current":4,"max":4});
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"s","card":"unit-follower"}]);
    let mut game = Game::new(catalog(), &initial, &Value::Null, &Value::Null, "set-cost").unwrap();
    game.load_internal_card("unit-follower", &program).unwrap();
    assert_eq!(
        cost_observation::preview(&game, Viewer::P1).cost.total_pp,
        Some(4)
    );
    assert!(matches!(
        game.play_internal_card("s", PlayerId { seat: 1 }).unwrap(),
        CardPlay::Entered(_)
    ));
    assert_eq!(
        game.projection(View::Referee).unwrap()["P1"]["pp"]["current"],
        0
    );
    let mut free = Game::new(catalog(), &initial, &Value::Null, &Value::Null, "free-cost").unwrap();
    free.load_internal_card(
        "unit-follower",
        &own_costs(vec![CostChange::Delta {
            amount: Expr::Literal(Int(-2)),
        }]),
    )
    .unwrap();
    assert_eq!(
        cost_observation::preview(&free, Viewer::P1).cost.total_pp,
        Some(0)
    );
    free.play_internal_card("s", PlayerId { seat: 1 }).unwrap();
    assert_eq!(
        free.projection(View::Referee).unwrap()["P1"]["pp"]["current"],
        4
    );
}

fn player_discount_program(filters: &Value, copies: usize) -> WellFormedCardProgram {
    let mut tree = fanfare::expanded::tree().clone();
    let mut entry = tree["cards"]["BP08-038"]["abilities"][0].clone();
    entry.as_object_mut().unwrap().remove("fanfare");
    let step = json!({"player_effect":{"who":"self","until":"turn","effect":{"cost_mod":{"when_playing":filters,"delta":-1,"next_only":true}}}});
    entry["activate"] = json!({"cost":{"pp":0},"do":vec![step;copies]});
    tree["cards"] =
        json!({"unit-follower":{"meta":tree["cards"]["BP08-038"]["meta"],"abilities":[entry]}});
    lowerer()
        .lower(&tree)
        .unwrap()
        .remove("unit-follower")
        .unwrap()
}

#[test]
fn one_matching_play_consumes_all_stacked_player_discounts() {
    let program = player_discount_program(&json!({"who":"self","kind":"follower"}), 2);
    let mut initial = setup(1, json!([]));
    initial["players"]["P1"]["pp"] = json!({"current":10,"max":10});
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"provider","card":"unit-follower"}]);
    initial["players"]["P1"]["zones"]["hand"] =
        json!([{"id":"first","card":"unit-follower"},{"id":"second","card":"unit-follower"}]);
    let mut game = Game::new(
        catalog_with_cost(&json!("3")),
        &initial,
        &Value::Null,
        &Value::Null,
        "stacked-next",
    )
    .unwrap();
    game.load_internal_card("unit-follower", &program).unwrap();
    let activation = game
        .activate_internal_card(
            "provider",
            program.card().abilities[0].node.id,
            PlayerId { seat: 1 },
        )
        .unwrap();
    assert!(matches!(activation, CardPlay::Resolved(_)));
    game.resume_internal_card().unwrap();
    let observed = game.observe(Viewer::P1).unwrap();
    let player = observed
        .players
        .iter()
        .find(|player| player.player == Viewer::P1)
        .unwrap();
    assert_eq!(
        player
            .effects
            .iter()
            .filter(|effect| effect.change
                == InstalledChange::PlayerCost {
                    change: NumberChange::Add(-1),
                    limited: true
                })
            .count(),
        2
    );
    assert_eq!(observed.costs.cards.len(), 2);
    assert!(
        observed
            .costs
            .cards
            .iter()
            .all(|card| card.cost.total_pp == Some(1))
    );
    game.play_internal_card("first", PlayerId { seat: 1 })
        .unwrap();
    game.resume_internal_card().unwrap();
    assert_eq!(
        game.projection(View::Referee).unwrap()["P1"]["pp"]["current"],
        9
    );
    game.play_internal_card("second", PlayerId { seat: 1 })
        .unwrap();
    assert_eq!(
        game.projection(View::Referee).unwrap()["P1"]["pp"]["current"],
        6
    );
}

#[test]
fn explicit_ex_filter_uses_play_origin_and_does_not_consume_on_a_hand_play() {
    let program = player_discount_program(
        &json!({"any_of":[{"who":"self","zone":"ex","kind":"follower"},{"who":"self","zone":"ex","name":"nonmatching"}]}),
        1,
    );
    let mut initial = setup(1, json!([]));
    initial["players"]["P1"]["pp"] = json!({"current":10,"max":10});
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"provider","card":"unit-follower"}]);
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"hand","card":"unit-follower"}]);
    initial["players"]["P1"]["zones"]["ex"] = json!([{"id":"ex","card":"unit-follower"}]);
    let mut game = Game::new(
        catalog_with_cost(&json!("3")),
        &initial,
        &Value::Null,
        &Value::Null,
        "origin-next",
    )
    .unwrap();
    game.load_internal_card("unit-follower", &program).unwrap();
    game.activate_internal_card(
        "provider",
        program.card().abilities[0].node.id,
        PlayerId { seat: 1 },
    )
    .unwrap();
    game.resume_internal_card().unwrap();
    game.play_internal_card("hand", PlayerId { seat: 1 })
        .unwrap();
    game.resume_internal_card().unwrap();
    assert_eq!(
        game.projection(View::Referee).unwrap()["P1"]["pp"]["current"],
        7
    );
    game.play_internal_card("ex", PlayerId { seat: 1 }).unwrap();
    assert_eq!(
        game.projection(View::Referee).unwrap()["P1"]["pp"]["current"],
        5
    );
}

#[test]
fn player_cost_filter_cannot_authorize_a_deck_read() {
    let mut program = player_discount_program(&json!({"who":"self","kind":"follower"}), 1)
        .card()
        .clone();
    let Node::Instruction { instruction } =
        &mut program.abilities[0].node.body.as_mut().unwrap().steps[0].node
    else {
        panic!("installation")
    };
    let Action::InstallEffect { effect, .. } = &mut instruction.action else {
        panic!("installation")
    };
    let Effect::CostModifier {
        subjects: Selector::Union { sets },
        ..
    } = effect.as_mut()
    else {
        panic!("cost subjects")
    };
    let Selector::Zone { zone, .. } = &mut sets[0] else {
        panic!("cost zone")
    };
    *zone = ZoneKind::Deck;
    let checked = WellFormedCardProgram::check(program).unwrap();
    let initial = setup(1, json!([]));
    let mut game = Game::new(
        catalog_with_cost(&json!("3")),
        &initial,
        &Value::Null,
        &Value::Null,
        "private-cost-filter",
    )
    .unwrap();
    assert!(matches!(
        game.load_internal_card("unit-follower", &checked),
        Err(sve_engine::EngineFailure::Unsupported(_))
    ));
}

#[test]
fn an_unloaded_player_cost_installation_rolls_back_before_save() {
    let card = player_discount_program(&json!({"who":"self","kind":"follower"}), 1);
    let body = card.card().abilities[0].node.body.as_ref().unwrap().clone();
    let program = WellFormedProgram::check(body).unwrap();
    let initial = setup(1, json!([]));
    let mut game = Game::new(
        catalog(),
        &initial,
        &Value::Null,
        &Value::Null,
        "installed-cost-save",
    )
    .unwrap();
    let before = serde_json::to_value(&game).unwrap();
    assert!(matches!(
        game.execute_internal(&program, &source("unit-follower"), context(1)),
        Err(sve_engine::EngineFailure::Unsupported(_))
    ));
    assert_eq!(
        serde_json::to_value(&game).unwrap(),
        before,
        "unloaded card authority cannot leave a partially installed fee or lose it on save"
    );
}

#[test]
fn own_other_hand_count_is_live_at_quotation_and_excludes_only_the_source() {
    let tree = exchange::candidate(
        "unit-follower",
        json!({"cost_delta":{
            "if":{"cmp":{"left":{"count":{"who":"self","zone":"hand","other":true}},"op":"le","right":2}},
            "delta":-5
        }}),
        false,
    );
    let program = lowerer()
        .lower(&tree)
        .unwrap()
        .remove("unit-follower")
        .unwrap();
    for (origin, others, expected) in [("hand", 2, 5), ("hand", 3, 10), ("ex", 2, 5), ("ex", 3, 10)]
    {
        let mut initial = setup(1, json!([]));
        initial["players"]["P1"]["pp"] = json!({"current":10,"max":10});
        initial["players"]["P1"]["zones"]["field"] = json!([]);
        initial["players"]["P1"]["zones"]["hand"] = json!(
            (0..others)
                .map(|i| json!({"id":format!("other-{i}"),"card":"unit-spell"}))
                .collect::<Vec<_>>()
        );
        let source = json!({"id":"s","card":"unit-follower"});
        if origin == "hand" {
            initial["players"]["P1"]["zones"]["hand"]
                .as_array_mut()
                .unwrap()
                .push(source);
        } else {
            initial["players"]["P1"]["zones"]["ex"] = json!([source]);
        }
        let mut game = Game::new(
            catalog_with_cost(&json!("10")),
            &initial,
            &Value::Null,
            &Value::Null,
            "other-hand-count",
        )
        .unwrap();
        game.load_internal_card("unit-follower", &program).unwrap();
        game.load_internal_card("unit-spell", &card(vec![]))
            .unwrap();
        let observation = game.observe(Viewer::P1).unwrap();
        let source_handle = observation.players[0]
            .zones
            .iter()
            .flat_map(|zone| &zone.cards)
            .find(|card| card.card.properties.card == "unit-follower")
            .unwrap()
            .card
            .handle
            .clone();
        let quote = observation
            .costs
            .cards
            .iter()
            .find(|quote| quote.card == source_handle)
            .unwrap();
        assert_eq!(
            quote.cost.total_pp,
            Some(expected),
            "the source quotation excludes only itself"
        );
        game.play_internal_card("s", PlayerId { seat: 1 }).unwrap();
        assert_eq!(
            game.projection(View::Referee).unwrap()["P1"]["pp"]["current"],
            10 - expected
        );
    }
}

#[test]
fn other_hand_cost_count_keeps_plain_private_zone_counts_closed() {
    let candidate = |count| {
        exchange::candidate(
            "unit-follower",
            json!({"cost_delta":{
                "if":{"cmp":{"left":{"count":count},"op":"le","right":2}},
                "delta":-5
            }}),
            false,
        )
    };
    for zone in ["field", "ex", "cemetery"] {
        lowerer()
            .lower(&candidate(json!({"who":"self","zone":zone})))
            .unwrap();
    }
    lowerer()
        .lower(&candidate(json!({"who":"self","zone":"hand","other":true})))
        .unwrap();
    for who in ["self", "opp"] {
        for zone in ["hand", "deck"] {
            let Err(error) = lowerer().lower(&candidate(json!({"who":who,"zone":zone}))) else {
                panic!("plain {who} {zone} count must retain its closed cost boundary")
            };
            assert_eq!(error.code, "unsupported_construct");
            assert_eq!(
                error.path,
                "/cards/unit-follower/abilities/0/play/cost_delta"
            );
        }
    }
}
