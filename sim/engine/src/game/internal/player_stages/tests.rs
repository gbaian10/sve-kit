use super::*;
use crate::catalog::Catalog;
use crate::game::internal::repeated_moves;
use crate::game::internal::{Context, DeclarationMode, RuntimeAbilitySource};
use crate::ir::*;
use alloc::collections::{BTreeMap, VecDeque};
use alloc::sync::Arc;
use serde_json::{Value, json};

fn fixture() -> Game {
    let snapshot = json!({"number":"unit","faces":[{"name":"unit","card_class":"ニュートラル","card_type":"フォロワー","cost":"1","power":"2","hp":"3","traits":[],"text":null,"sections":[]}]}).to_string();
    let registry = json!({"format":1_u8,"kind":"keyword_registry","rule_names":{}}).to_string();
    let document =
        json!({"format":1_u8,"kind":"fixture_cards","cards":{"unit":{"status":"complete"}}})
            .to_string();
    let catalog = Arc::new(
        Catalog::from_fixture_documents(&snapshot, &registry, &[("unit.yaml".into(), document)])
            .unwrap(),
    );
    let initial = json!({"history":"explicit","turn":{"active":"P1","first_player":"P1","phase":"main","elapsed_turns":{"P1":3_u8,"P2":2_u8}},"players":{
        "P1":{"leader":{"class":"ニュートラル","life":20_u8},"pp":{"current":2_u8,"max":2_u8},"ep":0_u8,"sep":0_u8,"zones":{}},
        "P2":{"leader":{"class":"ニュートラル","life":20_u8},"pp":{"current":2_u8,"max":2_u8},"ep":0_u8,"sep":0_u8,"zones":{"field":[{"id":"s","card":"unit"}],"deck":[{"id":"d0","card":"unit"},{"id":"d1","card":"unit"}]}}
    }});
    Game::new(
        catalog,
        &initial,
        &Value::Null,
        &Value::Null,
        "stage-boundaries",
    )
    .unwrap()
}

fn execution(game: &mut Game) -> Execution {
    Execution {
        plan: None,
        terminated: false,
        context: Context {
            source: "s".into(),
            generation: Generation(0),
            controller: PlayerId { seat: 2 },
        },
        id: ExecutionId(1),
        naming: super::super::Naming::Own,
        timestamp: 1,
        ids: game.internal_identities().unwrap(),
        todo: VecDeque::new(),
        procedures: Vec::new(),
        repeats: repeated_moves::State::default(),
        slots: BTreeMap::new(),
        receipts: BTreeMap::new(),
        cost_materials: BTreeMap::new(),
        hand_cost_groups: BTreeMap::new(),
        movement_capacity: BTreeMap::new(),
        material_selections: BTreeMap::new(),
        effect_evolution_destinations: BTreeMap::new(),
        facts: super::super::fact_log::Facts::default(),
        fusion_material_pending: vec![],
        waiting: None,
        question_stage: None,
        play_phase: None,
        processing_disclosure: super::super::processing::ProcessingDisclosure::default(),
        number_declarations: Vec::new(),
        play_declarations: Vec::new(),
        pp_payments: Vec::new(),
        cost_spec_payments: Vec::new(),
        exchange_payments: Vec::new(),
        target_declarations: Vec::new(),
        destroy_guards: Vec::new(),
        look_viewers: BTreeMap::new(),
        player_receipt_links: BTreeMap::new(),
        reveals: Vec::new(),
        allocations: BTreeMap::new(),
        origin: None,
        ability: Some(RuntimeAbilitySource {
            holder: ObjectRef {
                id: ObjectId(1),
                generation: Generation(0),
            },
            instance: AbilityInstanceId(1),
            controller: PlayerId { seat: 2 },
            definition: AbilityId(1),
        }),
        source_information: None,
        trigger_occurrence: None,
        event_reads: super::super::event_reads::EventReads::default(),
        targets: BTreeMap::new(),
        selected_target_names: BTreeMap::new(),
        play: None,
        spell: false,
        field_entry: false,
        declaration_mode: DeclarationMode::Live,
        play_origin: None,
        play_origin_object: None,
        card_payment: None,
        play_counts: BTreeMap::new(),
        ward_entries: Vec::new(),
        copied_holder: None,
        creating: None,
        nested: None,
        cost_override: None,
        play_origin_player: None,
        began: 0,
    }
}

#[test]
fn player_instruction_boundary_sets_the_source_and_restores_it_on_success_and_error() {
    let mut game = fixture();
    let mut execution = execution(&mut game);
    let original_epoch = game.state.ir_epoch.value();
    for fail in [false, true] {
        let result = game.internal_instruction_boundary(&mut execution, |board, state| {
            assert_eq!(board.card_runtime.control.active_source, state.ability);
            if fail {
                Err(invalid("boundary test"))
            } else {
                Ok(())
            }
        });
        assert_eq!(result.is_err(), fail);
        assert_eq!(game.card_runtime.control.active_source, None);
    }
    assert_eq!(game.state.ir_epoch.value(), original_epoch + 2);
}

#[test]
fn player_stages_advance_each_draw_instruction_snapshot() {
    let mut game = fixture();
    let mut execution = execution(&mut game);
    let original_epoch = game.state.ir_epoch.value();
    let player = Binding::new(1, ScopeId(1));
    let span = SourceSpan::from(SpanFields {
        card_id: "unit".into(),
        card_no: "unit".into(),
        face: "0".into(),
        owner: "card".into(),
        field: "text".into(),
        line: 1,
        fragment: None,
        section: None,
        scope: "fragment".into(),
        author_path: "synthetic".into(),
    });
    let source = AbilitySource {
        holder: ObjectOperand::SourceHolder {},
        origin: AbilityOrigin::Printed {
            face: FaceId("0".into()),
            line: Nat(1),
        },
        controller: PlayerRef::Controller {},
    };
    let steps = (1..=2)
        .map(|id| Located {
            source: span.clone(),
            node: Node::Instruction {
                instruction: Box::new(Instruction {
                    id: InstructionId(id),
                    receipt: ReceiptId(id),
                    actor: PlayerRef::Bound { binding: player },
                    source: source.clone(),
                    context: InstructionContext::Effect,
                    precondition: None,
                    action: Action::Draw {
                        player: PlayerRef::Bound { binding: player },
                        count: Expr::Literal(Int(0)),
                        mode: StepwiseMode::Exact,
                    },
                }),
            },
        })
        .collect();
    let control = Control::EachPlayer {
        players: PlayerSet {
            relative_to: PlayerRef::Controller {},
            relation: PlayerRelation::All,
            cardinality: Cardinality {
                minimum: Nat(0),
                maximum: None,
            },
            text_quantifier: TextQuantifier::All,
        },
        player,
        stages: vec![PlayerStage {
            body: Program {
                scope: ScopeId(2),
                steps,
            },
            mode: StageMode::NonChoiceSimultaneous {},
        }],
        choice_order: PlayerOrder::TurnPlayerFirst,
    };
    game.internal_nonchoice_player_stages(&mut execution, &control)
        .unwrap();
    assert_eq!(game.state.ir_epoch.value(), original_epoch + 2);
    assert_eq!(game.card_runtime.control.active_source, None);
}

#[test]
fn prohibited_empty_deck_does_not_fail_while_the_other_player_finishes_drawing() {
    let mut game = fixture();
    let origin = AbilitySource {
        holder: ObjectOperand::SourceHolder {},
        origin: AbilityOrigin::Printed {
            face: FaceId("0".into()),
            line: Nat(1),
        },
        controller: PlayerRef::Controller {},
    };
    let card = WellFormedCardProgram::check(CardProgram {
        card_play_costs: vec![],
        abilities: vec![Located {
            source: SourceSpan::from(SpanFields {
                card_id: "unit".into(),
                card_no: "unit".into(),
                face: "0".into(),
                owner: "card".into(),
                field: "text".into(),
                line: 1,
                fragment: None,
                section: None,
                scope: "fragment".into(),
                author_path: "synthetic".into(),
            }),
            node: draw_restrictions::ability(origin, ScopeId(1), PlayerRelation::Opponents),
        }],
    })
    .unwrap();
    game.load_internal_card("unit", &card).unwrap();
    let mut execution = execution(&mut game);
    let instruction = Instruction {
        id: InstructionId(1),
        receipt: ReceiptId(1),
        actor: PlayerRef::Controller {},
        source: AbilitySource {
            holder: ObjectOperand::SourceHolder {},
            origin: AbilityOrigin::Printed {
                face: FaceId("0".into()),
                line: Nat(1),
            },
            controller: PlayerRef::Controller {},
        },
        context: InstructionContext::Effect,
        precondition: None,
        action: Action::Draw {
            player: PlayerRef::Controller {},
            count: Expr::Literal(Int(3)),
            mode: StepwiseMode::Exact,
        },
    };
    game.internal_player_draws(
        &mut execution,
        &instruction,
        &[(PlayerId { seat: 1 }, 3), (PlayerId { seat: 2 }, 3)],
    )
    .unwrap();
    assert!(!game.state.draws_failed.contains("P1"));
    assert!(game.state.draws_failed.contains("P2"));
    assert_eq!(game.zone_ids("P1", "hand").count(), 0);
    assert_eq!(game.zone_ids("P2", "hand").count(), 2);
    assert_eq!(
        execution.receipts[&ReceiptId(1)],
        InstructionOutcome::Cards(CardQuantityOutcome {
            requested: Int(6),
            actual: Nat(2)
        })
    );
}

fn integer_capture(id: u64, value: Expr<Int>) -> Capture {
    Capture::Integer {
        at: CaptureTime::AtPlay {
            execution: ExecutionRef::Current {},
        },
        value,
        into: CaptureRef {
            binding: Binding::new(id, ScopeId(9)),
        },
    }
}

fn captured_integer(id: u64) -> Expr<Int> {
    Expr::Captured(CaptureRef {
        binding: Binding::new(id, ScopeId(9)),
    })
}

#[test]
fn captures_read_only_the_entry_slots_and_keep_existing_ones() {
    let mut game = fixture();
    let mut execution = execution(&mut game);
    execution
        .capture(&game, &integer_capture(1, Expr::Literal(Int(7))))
        .unwrap();
    execution
        .captures(
            &game,
            &[
                integer_capture(1, Expr::Literal(Int(1))),
                integer_capture(2, captured_integer(1)),
            ],
        )
        .unwrap();
    assert_eq!(execution.integer(&game, &captured_integer(1)), Ok(Int(7)));
    assert_eq!(execution.integer(&game, &captured_integer(2)), Ok(Int(7)));
    let mut fresh = self::execution(&mut game);
    let error = fresh
        .captures(
            &game,
            &[
                integer_capture(3, Expr::Literal(Int(3))),
                integer_capture(4, captured_integer(3)),
            ],
        )
        .unwrap_err();
    assert_eq!(error, invalid("missing signed binding"));
    assert_eq!(
        fresh.integer(&game, &captured_integer(3)),
        Ok(Int(3)),
        "a slot captured before the failure is kept"
    );
    assert_eq!(
        fresh.integer(&game, &captured_integer(4)),
        Err(invalid("missing signed binding"))
    );
}

#[test]
fn captures_into_one_new_slot_twice_fail_after_keeping_the_first() {
    let mut game = fixture();
    let mut execution = execution(&mut game);
    let duplicate = execution
        .captures(
            &game,
            &[
                integer_capture(5, Expr::Literal(Int(5))),
                integer_capture(5, Expr::Literal(Int(6))),
                integer_capture(6, captured_integer(99)),
            ],
        )
        .unwrap_err();
    assert_eq!(duplicate, invalid("duplicate capture slot"));
    assert_eq!(execution.integer(&game, &captured_integer(5)), Ok(Int(5)));

    let missing_binding = execution
        .captures(
            &game,
            &[
                integer_capture(7, Expr::Literal(Int(7))),
                integer_capture(7, captured_integer(99)),
            ],
        )
        .unwrap_err();
    assert_eq!(missing_binding, invalid("missing signed binding"));
    assert_eq!(execution.integer(&game, &captured_integer(7)), Ok(Int(7)));
}
