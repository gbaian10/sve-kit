use super::*;

fn selected() -> &'static SelectedEffects {
    static SELECTED: OnceLock<SelectedEffects> = OnceLock::new();
    SELECTED.get_or_init(|| {
        let (mut snapshot, keywords, mut input) = producer_inputs();
        snapshot = snapshot.lines().map(|line| {
            let mut row: Value = serde_json::from_str(line).unwrap();
            if row["number"] == "producer" { row["faces"][0]["name"] = json!("movement producer"); }
            row.to_string()
        }).collect::<Vec<_>>().join("\n");
        snapshot.push('\n');
        let face = snapshot.lines().map(|line| serde_json::from_str::<Value>(line).unwrap())
            .find(|entry| entry["number"] == "BP01-037").unwrap()["faces"][0].clone();
        for (number, kind, traits) in [("movement-unit", "フォロワー", json!(["乗物"])),
            ("movement-other", "フォロワー", json!(["反例"])),
            ("movement-token", "フォロワー・トークン", json!(["乗物"])),
            ("movement-enemy", "フォロワー", json!(["反例"])), ("movement-amulet", "アミュレット", json!(["乗物"])), ("played-spell", "スペル", json!(["アルカナ", "魔法使い"]))] {
            let mut material = face.clone();
            material["name"] = json!(if number == "movement-enemy" {"movement enemy"} else {"movement material"});
            material["text"] = Value::Null;
            material["sections"] = json!([]);
            material["card_type"] = json!(kind);
            material["traits"] = traits;
            if number == "played-spell" { material["cost"] = json!("1"); }
            material["power"] = json!(if kind.contains("フォロワー") {"10"} else {"-"});
            material["hp"] = json!(if kind.contains("フォロワー") {"20"} else {"-"});
            snapshot.push_str(&json!({"number":number,"faces":[material]}).to_string());
            snapshot.push('\n');
            input["documents"].as_array_mut().unwrap().push(json!([
                format!("{number}.yaml"),format!("format: 1\nkind: fixture_cards\ncards:\n  {number}:\n    status: complete\n")
            ]));
        }
        for (number, power, traits) in [
            ("combat-high", "4", json!(["妖精", "狩人", "ドラゴニュート", "武闘竜人"])),
            ("combat-low", "3", json!(["妖精", "狩人", "ドラゴニュート", "武闘竜人"])),
            ("combat-other", "4", json!(["反例"])),
        ] {
            let mut material = face.clone();
            material["name"] = json!("combat material");
            material["text"] = Value::Null;
            material["sections"] = json!([]);
            material["card_type"] = json!("フォロワー");
            material["traits"] = traits;
            material["power"] = json!(power);
            material["hp"] = json!("20");
            snapshot.push_str(&json!({"number":number,"faces":[material]}).to_string());
            snapshot.push('\n');
            input["documents"].as_array_mut().unwrap().push(json!([
                format!("{number}.yaml"),format!("format: 1\nkind: fixture_cards\ncards:\n  {number}:\n    status: complete\n")
            ]));
        }
        repository::selection_with_rules_from(&snapshot, &keywords, &input)
    })
}

pub(super) fn move_material(from: ZoneKind, to: OwnerZone) -> Action {
    move_named(from, to, "movement material")
}

pub(super) fn move_named(from: ZoneKind, to: OwnerZone, name: &str) -> Action {
    let mut action = movement(to);
    let Action::Move { objects, .. } = &mut action else {
        panic!("movement producer")
    };
    *objects = subjects_in(from);
    let Selector::Zone {
        binding, predicate, ..
    } = objects
    else {
        panic!("material selector")
    };
    **predicate = Expr::Compute(Box::new(Predicate::NamesIntersect {
        left: Expr::Live(Box::new(NamesRead::Names {
            object: ObjectView::Current {
                object: Box::new(ObjectOperand::Bound { binding: *binding }),
            },
        })),
        right: Expr::Literal(vec![CardName(name.into())]),
    }));
    action
}

pub(super) fn position(card: &str, active: &str, material: &str, side: &str, zone: &str) -> Value {
    let mut value = draw_position();
    value["turn"]["active"] = json!(active);
    value["players"]["P1"]["zones"]["field"] = json!([{"id":"source","card":card}]);
    value["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"movement-enemy"}]);
    let entry = json!({"id":"material","card":material});
    if value["players"][side]["zones"][zone].is_null() {
        value["players"][side]["zones"][zone] = json!([]);
    }
    value["players"][side]["zones"][zone]
        .as_array_mut()
        .unwrap()
        .push(entry);
    value
}

pub(super) fn prepared(value: &Value, action: Action) -> Game {
    prepared_program(value, &producer(action))
}

pub(super) fn prepared_program(value: &Value, program: &WellFormedCardProgram) -> Game {
    let mut game = with_selected_producer_program(value, program, selected());
    let empty = WellFormedCardProgram::check(CardProgram {
        abilities: vec![],
        card_play_costs: vec![],
    })
    .unwrap();
    for number in [
        "combat-high",
        "combat-low",
        "combat-other",
        "movement-unit",
        "movement-other",
        "movement-token",
        "movement-enemy",
        "movement-amulet",
    ] {
        game.load_internal_card(number, &empty).unwrap();
    }
    game.load_internal_card("played-spell", &spell_material())
        .unwrap();
    game
}

// A synthetic spell supplies a real paid card-play boundary without admitting another official card.
fn spell_material() -> WellFormedCardProgram {
    let mut card = producer_steps(vec![]).card().clone();
    let located = card.abilities.first_mut().unwrap();
    located.source.card_id = "played-spell".into();
    located.source.card_no = "played-spell".into();
    let ability = &mut located.node;
    ability.kind = AbilityKind::Spell;
    ability.active_zones = vec![ZoneKind::Resolution];
    ability.play.as_mut().unwrap().costs = CostSpec::Ordered {
        steps: vec![CostStep {
            keyword: None,
            instruction: Box::new(Instruction {
                id: InstructionId(1),
                receipt: ReceiptId(1),
                actor: PlayerRef::Controller {},
                source: ability.source.clone(),
                precondition: None,
                context: InstructionContext::Cost,
                action: Action::Resource {
                    player: PlayerRef::Controller {},
                    resource: Resource::PpCurrent,
                    operation: ResourceOperation::Pay,
                    amount: Expr::Literal(Int(1)),
                },
            }),
            materials: None,
        }],
    };
    WellFormedCardProgram::check(card).unwrap()
}

pub(super) fn finish_checks(game: &mut Game) {
    while game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
        game.resume_internal_card().unwrap();
    }
}

pub(super) fn resolve_event(game: &mut Game, number: &str, count: usize) {
    let question = game.internal_pending_choice().unwrap();
    if count == 0 {
        assert!(question.is_none(), "the counterexample does not subscribe");
        return;
    }
    let question = question.unwrap();
    let InputDomain::Pending(options) = &question.domain else {
        panic!("pending movement event")
    };
    assert_eq!(
        options.len(),
        count,
        "each successful movement contributes one occurrence"
    );
    assert!(
        options.iter().all(|option| option.card == number),
        "only the actual observer subscribes"
    );
    let mut play = game
        .answer_internal_card(
            question.actor,
            question.token,
            Answer::Pending(options[0].handle),
        )
        .unwrap();
    while let CardPlay::Awaiting(declaration) = play {
        let InputDomain::Targets(domain) = &declaration.domain else {
            panic!("formal enemy follower target")
        };
        let target = domain
            .members
            .iter()
            .find(|member| member.card.as_deref() == Some("movement-enemy"))
            .unwrap();
        play = game
            .answer_internal_card(
                declaration.actor,
                declaration.token,
                Answer::Targets(vec![target.handle]),
            )
            .unwrap();
    }
    assert!(
        !matches!(play, CardPlay::Cancelled),
        "the printed occurrence has a legal target"
    );
    finish_checks(game);
}

#[test]
fn bp11_008_printings_filter_vehicle_ex_entries_and_declare_damage_targets() {
    for card in ["BP11-008", "BP11-P03"] {
        for (active, side, material, expected) in [
            ("P1", "P1", "movement-unit", true),
            ("P1", "P1", "movement-other", false),
            ("P1", "P2", "movement-unit", false),
            ("P2", "P1", "movement-unit", false),
        ] {
            let mut game = prepared(
                &position(card, active, material, side, "field"),
                move_material(ZoneKind::Field, OwnerZone::Ex),
            );
            activate(&mut game, active);
            finish_checks(&mut game);
            resolve_event(&mut game, card, usize::from(expected));
            assert_eq!(
                game.projection(View::Referee).unwrap()["objects"]["enemy"]["damage"],
                if expected { 3_u8 } else { 0_u8 }
            );
        }
    }
}

#[test]
fn a_two_follower_batch_admits_two_occurrences_and_keeps_the_departure_controller() {
    let mut value = position("BP05-076", "P1", "movement-unit", "P1", "field");
    value["players"]["P1"]["zones"]["field"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"second","card":"movement-unit","owner":"P2"}));
    let mut game = prepared(&value, move_material(ZoneKind::Field, OwnerZone::Cemetery));
    let before = game.projection(View::Referee).unwrap()["objects"]["source"]["power"]
        .as_u64()
        .unwrap();
    activate(&mut game, "P1");
    finish_checks(&mut game);
    resolve_event(&mut game, "BP05-076", 2);
    resolve_event(&mut game, "BP05-076", 1);
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(state["objects"]["source"]["power"], before + 2);
    assert!(
        state["P2"]["cemetery"]
            .as_array()
            .unwrap()
            .contains(&json!("second")),
        "a stolen follower returns to its owner's cemetery while triggering its former controller's observer"
    );
}

#[test]
fn two_vehicle_ex_entries_admit_two_independent_damage_occurrences() {
    let mut value = position("BP11-008", "P1", "movement-unit", "P1", "field");
    value["players"]["P1"]["zones"]["field"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"second","card":"movement-unit"}));
    let mut game = prepared(&value, move_material(ZoneKind::Field, OwnerZone::Ex));
    activate(&mut game, "P1");
    finish_checks(&mut game);
    resolve_event(&mut game, "BP11-008", 2);
    resolve_event(&mut game, "BP11-008", 1);
    let after = game.projection(View::Referee).unwrap();
    assert_eq!(after["objects"]["enemy"]["damage"], 6_u8);
    assert_eq!(after["P1"]["ex"], json!(["material", "second"]));
}

fn paula_to_ex(board: &mut Game, cards: &[&str]) {
    assert_eq!(
        board
            .internal_rule_action(&json!({
                "do":"evolve","source":"paula","evolve_card":"form","face":1_u8,"pay":{"pp":1_u8}
            }))
            .unwrap()
            .outcome,
        "resolved",
        "Paula must evolve to the face that sends cards to EX"
    );
    finish_checks(board);
    let pending = resolve_pending_card(board, "BP09-005");
    let question = await_card_choice(pending);
    let InputDomain::Targets(domain) = &question.domain else {
        panic!("Paula chooses cards for EX");
    };
    let targets = cards
        .iter()
        .map(|card| {
            domain
                .members
                .iter()
                .find(|member| member.card.as_deref() == Some(*card))
                .unwrap()
                .handle
        })
        .collect();
    resolved(
        board
            .answer_internal_card(question.actor, question.token, Answer::Targets(targets))
            .unwrap(),
    );
    finish_checks(board);
}

#[test]
fn vermin_hunter_sees_the_vehicle_even_when_paula_moves_both_to_ex() {
    for both in [false, true] {
        let mut initial = draw_position();
        initial["players"]["P1"]["zones"]["field"] = json!([
            {"id":"paula","card":"BP09-004"},
            {"id":"hunter","card":"BP11-008"},
            {"id":"vehicle","card":"BP11-T03"}
        ]);
        initial["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"form","card":"BP09-005"}]);
        initial["players"]["P2"]["zones"]["field"] =
            json!([{"id":"enemy","card":"BP01-037","state":{"hp":5_u8,"max_hp":5_u8}}]);
        let mut board = game(&initial);

        let cards: &[&str] = if both {
            &["BP11-008", "BP11-T03"]
        } else {
            &["BP11-T03"]
        };
        paula_to_ex(&mut board, cards);
        assert_eq!(
            state(&board)["P1"]["ex"],
            if both {
                json!(["hunter", "vehicle"])
            } else {
                json!(["vehicle"])
            }
        );
        let damage = resolve_pending_card(&mut board, "BP11-008");
        resolved(choose_card_by_number(&mut board, damage, "BP01-037"));
        finish_checks(&mut board);
        assert!(board.internal_pending_choice().unwrap().is_none());
        assert_eq!(state(&board)["objects"]["enemy"]["damage"], 3_u8);
    }
}

#[test]
fn tia_sees_her_own_move_to_ex_only_if_her_turn_limit_is_available() {
    for (already_used, granted) in [(false, false), (true, false), (true, true)] {
        let mut initial = draw_position();
        let zones = &mut initial["players"]["P1"]["zones"];
        zones["field"] = json!([{"id":"paula","card":"BP09-004"}]);
        zones["evolve_deck"] = json!([{"id":"form","card":"BP09-005"}]);
        zones["deck"] = json!([{"id":"first","card":"BP01-171"},{"id":"second","card":"BP01-171"}]);
        if already_used {
            zones["hand"] = json!([{"id":"tia","card":"BP18-004"}]);
        } else {
            zones["field"]
                .as_array_mut()
                .unwrap()
                .push(json!({"id":"tia","card":"BP18-004"}));
        }
        let mut board = if granted {
            let mut tree = expanded::tree().clone();
            let mut card = tree["cards"]["BP01-041"].clone();
            card["abilities"][0]["activate"] = json!({
                "cost":{"pp":0_u8},
                "targets":[{"bind":"tia","from":{"who":"self","zone":"field","kind":"follower"},"n":1_u8}],
                "do":[{"grant":{
                    "on":"tia",
                    "abilities":[{"auto":{
                        "on":{"placed_ex":{"who":"self","sel":{"name":"ロイヤルクリスタリア・ティア"}}},
                        "do":[{"life":{"who":"self","delta":1_u8}}]
                    }}]
                }}]
            });
            tree["cards"] = json!({"producer":card});
            let program = lowerer().lower(&tree).unwrap().remove("producer").unwrap();
            with_selected_producer_program(&initial, &program, producer_selection())
        } else {
            game(&initial)
        };
        if already_used {
            let entered = board.play_internal_card("tia", actor()).unwrap();
            assert!(matches!(entered, CardPlay::Entered(_)));
            finish_checks(&mut board);
            resolved(resolve_pending_card(&mut board, "BP18-004"));
            finish_checks(&mut board);
            resolved(resolve_pending_card(&mut board, "BP18-004"));
            finish_checks(&mut board);
            assert_eq!(state(&board)["P1"]["hand"], json!(["first"]));
        }
        if granted {
            let grant = board
                .activate_internal_card("producer", AbilityId(1), actor())
                .unwrap();
            resolved(choose_card_by_number(&mut board, grant, "BP18-004"));
            finish_checks(&mut board);
        }

        paula_to_ex(&mut board, &["BP18-004"]);
        if !already_used {
            resolved(resolve_pending_card(&mut board, "BP18-004"));
            finish_checks(&mut board);
        }
        if granted {
            resolved(resolve_pending_card(&mut board, "producer"));
            finish_checks(&mut board);
        }
        assert!(board.internal_pending_choice().unwrap().is_none());
        assert_eq!(state(&board)["P1"]["hand"], json!(["first"]));
        assert_eq!(
            state(&board)["P1"]["leader"]["life"],
            if granted { 21_u8 } else { 20_u8 }
        );
        assert!(
            state(&board)["P1"]["ex"]
                .as_array()
                .unwrap()
                .contains(&json!("tia"))
        );
    }
}
