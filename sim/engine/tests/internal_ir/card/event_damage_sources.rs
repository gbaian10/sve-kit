use super::*;
use sve_engine::game::internal::InputDomain;
use sve_engine::game::player::Viewer;
use sve_engine::game::player::events::{ActionKind, EventKind, EventSubject};

fn source_tree(head: &Value, number: &str) -> Value {
    let mut tree = equipment_played::tree(head, number);
    tree["cards"][number]["abilities"][0]["line"] = json!(1);
    tree
}

fn observer(field_source: bool) -> Value {
    let mut auto = json!({
        "on":{"dealt_damage":{
            "who":"self", "sel":{"trait":"妖精"},
            "recipient":{"who":"opp","zone":"field","kind":"follower"},
            "during":{"turn":"self"}
        }},
        "aggregation":"batch",
        "do":[{"damage":{"to":{"leaders":"opponents"},"n":1}}]
    });
    if field_source {
        auto["on"]["dealt_damage"]["zone"] = json!("field");
    } else {
        auto["on"]["dealt_damage"]["kind"] = json!("ability");
        auto["per_turn"] = json!(1);
    }
    auto
}

fn printed_tree(auto: &Value) -> Value {
    source_tree(&json!({"auto":auto}), "unit-follower")
}

fn accepts_printed_shape(field_source: bool) {
    let auto = observer(field_source);
    let valid = lowerer()
        .lower(&printed_tree(&auto))
        .unwrap()
        .remove("unit-follower")
        .unwrap();
    let mut game = Game::new(
        catalog(),
        &setup(1, json!([])),
        &Value::Null,
        &Value::Null,
        "printed-damage-source",
    )
    .unwrap();
    game.load_internal_card("unit-follower", &valid).unwrap();
    for case in 0_u8..11 {
        let mut invalid = auto.clone();
        let header = invalid["on"]["dealt_damage"].as_object_mut().unwrap();
        match case {
            0 => {
                header.insert("who".into(), json!("opp"));
            }
            1 => {
                header.remove("sel");
            }
            2 => {
                header.remove("during");
            }
            3 => {
                header.insert("during".into(), json!({"turn":"opp"}));
            }
            4 => {
                header.insert("kind".into(), json!("combat"));
            }
            5 => {
                header.insert("zone".into(), json!("hand"));
            }
            6 => {
                header["sel"]["kind"] = json!("follower");
            }
            7 => {
                header["sel"]["name"] = json!("unit-follower");
            }
            8 => {
                header["sel"]["class"] = json!("ニュートラル");
            }
            9 => {
                header.insert("ref".into(), json!("this"));
            }
            _ => {
                if field_source {
                    header.insert("kind".into(), json!("ability"));
                } else {
                    header.remove("kind");
                }
            }
        }
        lowerer().lower(&printed_tree(&invalid)).unwrap_err();
    }
    let mut per_hit = auto;
    per_hit.as_object_mut().unwrap().remove("aggregation");
    let valid = lowerer()
        .lower(&printed_tree(&per_hit))
        .unwrap()
        .remove("unit-follower")
        .unwrap();
    game.load_internal_card("unit-follower", &valid)
        .unwrap_err();
}

#[test]
fn printed_own_field_trait_damage_accepts_any_kind_only_during_own_turn() {
    accepts_printed_shape(true);
}

#[test]
fn printed_own_trait_ability_damage_accepts_off_field_sources_with_a_turn_limit() {
    accepts_printed_shape(false);
}

fn trait_catalog(has_trait: bool) -> Arc<Catalog> {
    let (snapshot, registry, document) = catalog_documents(&json!("1"));
    let snapshot = snapshot
        .lines()
        .map(|line| {
            let mut row: Value = serde_json::from_str(line).unwrap();
            if row["number"] != "unit-amulet" && has_trait {
                row["faces"][0]["traits"] = json!(["妖精"]);
            }
            row.to_string()
        })
        .collect::<Vec<_>>()
        .join("\n");
    Arc::new(
        Catalog::from_fixture_documents(&snapshot, &registry, &[("unit.yaml".into(), document)])
            .unwrap(),
    )
}

fn field_hit(id: u64, amount: i64, own: bool) -> Located<Node> {
    let candidate = Binding::new(
        id.checked_add(90).unwrap(),
        ScopeId(id.checked_add(100).unwrap()),
    );
    let mut hit = damage(
        id,
        RecipientSet::Objects {
            objects: Selector::Zone {
                players: players(if own {
                    PlayerRelation::SelfPlayer
                } else {
                    PlayerRelation::Opponents
                }),
                zone: ZoneKind::Field,
                view: SelectionView::Current {},
                binding: candidate,
                predicate: Box::new(Expr::Compute(Box::new(Predicate::KindEquals {
                    left: Expr::Live(Box::new(KindRead::Kind {
                        object: ObjectView::Current {
                            object: Box::new(ObjectOperand::Bound { binding: candidate }),
                        },
                        view: CharacteristicView::Effective,
                    })),
                    right: Expr::Literal(CardKind::Follower),
                }))),
            },
        },
        amount,
    );
    if let Node::Instruction { instruction } = &mut hit.node
        && let Action::Damage { source, .. } = &mut instruction.action
    {
        *source = ObjectView::SourceInformation {};
    }
    hit
}

fn source_position(zone: &str, number: &str, state: &Value) -> Value {
    let mut initial = setup(1, json!([]));
    initial["players"]["P1"]["zones"]["hand"] = json!([]);
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"watch","card":"unit-amulet"}]);
    initial["players"]["P2"]["zones"]["field"] = json!([
        {"id":"f","card":"unit-follower","state":{"acted":true}},
        {"id":"g","card":"unit-follower","state":{"acted":true}}
    ]);
    initial["players"]["P1"]["zones"][zone]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"s","card":number,"state":state}));
    initial
}

fn source_game(
    initial: &Value,
    has_trait: bool,
    number: &str,
    source: &WellFormedCardProgram,
    watch: &WellFormedCardProgram,
) -> Game {
    let mut game = Game::new(
        trait_catalog(has_trait),
        initial,
        &Value::Null,
        &Value::Null,
        "damage-source-authority",
    )
    .unwrap();
    game.load_internal_card("unit-amulet", watch).unwrap();
    game.load_internal_card(number, source).unwrap();
    if number != "unit-follower" {
        game.load_internal_card("unit-follower", &card(vec![]))
            .unwrap();
    }
    game
}

fn printed_observer(field_source: bool) -> WellFormedCardProgram {
    lowerer()
        .lower(&source_tree(
            &json!({"auto":observer(field_source)}),
            "unit-amulet",
        ))
        .unwrap()
        .remove("unit-amulet")
        .unwrap()
}

fn source_board(
    field_source: bool,
    has_trait: bool,
    steps: Vec<Located<Node>>,
    zone: &str,
    number: &str,
    state: &Value,
) -> Game {
    let source = if number == "unit-follower" {
        card(vec![ability(1, steps)])
    } else {
        card(vec![play::spell(steps)])
    };
    source_game(
        &source_position(zone, number, state),
        has_trait,
        number,
        &source,
        &printed_observer(field_source),
    )
}

fn finish_source_checks(game: &mut Game) {
    while game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
        game.resume_internal_card().unwrap();
    }
}

fn observe_all(game: &mut Game) -> usize {
    finish_source_checks(game);
    let mut count = 0_usize;
    while let Some(question) = game.internal_pending_choice().unwrap() {
        assert!(
            matches!(&question.domain, InputDomain::Pending(_)),
            "the observer produces a pending ability question"
        );
        if let InputDomain::Pending(options) = question.domain {
            assert!(
                options.iter().all(|option| option.card == "unit-amulet"),
                "only the printed observer is pending"
            );
            assert_ne!(
                options.len(),
                0,
                "the pending question contains an occurrence"
            );
            resolved(
                game.answer_internal_card(
                    question.actor,
                    question.token,
                    Answer::Pending(options[0].handle),
                )
                .unwrap(),
            );
            count = count.checked_add(1).unwrap();
            assert!(
                count <= 2,
                "only the expected damage instructions can trigger"
            );
            finish_source_checks(game);
        }
    }
    count
}

#[test]
fn departed_sources_keep_their_field_zone_and_trait_without_reading_the_hand_generation() {
    for has_trait in [true, false] {
        let departure = movement::put(
            1,
            Selector::Objects {
                objects: vec![ObjectOperand::SourceHolder {}],
            },
            OwnerZone::Hand,
        );
        let mut game = source_board(
            true,
            has_trait,
            vec![departure, field_hit(2, 1, false)],
            "field",
            "unit-follower",
            &json!({}),
        );
        activate(&mut game, 1);
        assert_eq!(
            game.projection(View::Referee).unwrap()["P1"]["hand"],
            json!(["s"])
        );
        assert_eq!(observe_all(&mut game), usize::from(has_trait));
    }
}

#[test]
fn player_events_departed_source_cannot_reconnect_to_a_newly_revealed_hand_identity() {
    let departure = movement::put(
        1,
        Selector::Objects {
            objects: vec![ObjectOperand::SourceHolder {}],
        },
        OwnerZone::Hand,
    );
    let reveal = instruction(
        2,
        Action::Reveal {
            objects: Selector::Zone {
                players: PlayerSet {
                    cardinality: Cardinality {
                        minimum: Nat(1),
                        maximum: Some(Nat(1)),
                    },
                    ..players(PlayerRelation::SelfPlayer)
                },
                zone: ZoneKind::Hand,
                view: SelectionView::Current {},
                binding: Binding::new(90, ScopeId(1)),
                predicate: Box::new(Expr::Literal(Bool(true))),
            },
        },
    );
    let source = card(vec![ability(
        1,
        vec![departure, reveal, field_hit(3, 1, false)],
    )]);
    let mut initial = source_position("field", "unit-follower", &json!({}));
    initial["players"]["P1"]["zones"]["hand"] =
        json!([{"id":"indistinguishable-private-copy","card":"unit-follower"}]);
    let mut game = source_game(
        &initial,
        true,
        "unit-follower",
        &source,
        &printed_observer(true),
    );
    game.advance_player_input();
    activate(&mut game, 1);
    game.advance_player_input();
    let events = game.events(Viewer::P2, None).unwrap().collect::<Vec<_>>();
    assert_eq!(events.iter().filter(|event| matches!(&event.kind, EventKind::Action(action) if action.kind == ActionKind::Reveal)).count(), 2);
    let damage = events
        .iter()
        .filter_map(|event| match &event.kind {
            EventKind::Action(action) if action.kind == ActionKind::Damage => Some(action),
            EventKind::Action(_)
            | EventKind::Movement { .. }
            | EventKind::Phase(_)
            | EventKind::TurnStarted(_)
            | EventKind::Result { .. } => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(damage.len(), 2);
    for hit in damage {
        assert_eq!(
            hit.player,
            Some(Viewer::P1),
            "The typed damage controller is retained independently of the departed source"
        );
        let Some(EventSubject::Card(source)) = &hit.subjects[0] else {
            panic!("historical public source");
        };
        assert_eq!(
            source.handle, None,
            "An old field source cannot select one of the newly disclosed identical hand copies"
        );
        assert!(
            source.properties.state.as_ref().unwrap().stats.is_some(),
            "The source keeps its field snapshot rather than reading the new hand generation"
        );
    }
}
