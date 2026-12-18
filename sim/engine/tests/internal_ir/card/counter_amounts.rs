use super::*;
use sve_engine::EngineFailure;

fn change(operation: CounterOperation, amount: Expr<Nat>) -> Action {
    Action::Counter {
        holder: Holder::Object {
            object: ObjectOperand::SourceHolder {},
        },
        kind: CounterKind("test".into()),
        operation,
        amount,
    }
}

fn checked(value: Expr<Int>) -> Expr<Nat> {
    Expr::Compute(Box::new(NatOperation::CheckedInt { value }))
}

fn integer(value: Expr<Nat>) -> Expr<Int> {
    Expr::Compute(Box::new(IntOperation::FromNat { value }))
}

fn arithmetic(operation: Arithmetic, arguments: Vec<Expr<Int>>) -> Expr<Int> {
    Expr::Compute(Box::new(IntOperation::Arithmetic {
        operation,
        arguments,
    }))
}

fn count(zone_kind: ZoneKind) -> Expr<Nat> {
    let mut selector = zone(zone_kind, 1);
    if let Selector::Zone { binding, .. } = &mut selector {
        *binding = Binding::new(if zone_kind == ZoneKind::Ex { 10 } else { 9 }, ScopeId(1));
    }
    let Selector::Zone { players, .. } = &mut selector else {
        panic!("fixture structure")
    };
    players.relation = PlayerRelation::SelfPlayer;
    Expr::Live(Box::new(NatRead::ZoneCount { selector }))
}

fn source_counter() -> Expr<Nat> {
    Expr::Live(Box::new(NatRead::Counter {
        holder: Holder::Object {
            object: ObjectOperand::SourceHolder {},
        },
        kind: CounterKind("test".into()),
    }))
}

#[test]
fn unknown_signed_and_out_of_range_literal_counter_amounts_stay_closed_at_load() {
    for amount in [
        checked(Expr::Literal(Int(-1))),
        checked(arithmetic(
            Arithmetic::Subtract,
            vec![integer(count(ZoneKind::Hand)), Expr::Literal(Int(1))],
        )),
        Expr::Literal(Nat(u64::MAX)),
    ] {
        let program = card(vec![ability(
            1,
            vec![instruction(1, change(CounterOperation::Add {}, amount))],
        )]);
        let mut game = unloaded();
        let before = exact_authority(&game);
        assert!(matches!(
            game.load_internal_card("unit-follower", &program),
            Err(EngineFailure::Unsupported(_))
        ));
        assert_eq!(exact_authority(&game), before);
    }
}

#[test]
fn dynamic_counter_effects_do_not_authorize_dynamic_counter_payments() {
    for amount in [count(ZoneKind::Hand), checked(Expr::Literal(Int(0)))] {
        let program = card(vec![payment::paid_ability(
            vec![payment::pp(1), change(CounterOperation::Remove {}, amount)],
            vec![draw(1, 1)],
        )]);
        let mut game = unloaded();
        let before = exact_authority(&game);
        let result = game.load_internal_card("unit-follower", &program);
        assert!(
            matches!(result, Err(EngineFailure::Unsupported(_))),
            "{result:?}"
        );
        assert_eq!(exact_authority(&game), before);
    }
}

fn batch(amount: Expr<Nat>) -> WellFormedCardProgram {
    let binding = Binding::new(1, ScopeId(2));
    let mut action = change(CounterOperation::Add {}, amount);
    let Action::Counter { holder, .. } = &mut action else {
        panic!("fixture structure")
    };
    *holder = Holder::Object {
        object: ObjectOperand::Bound { binding },
    };
    card(vec![ability(
        1,
        vec![Located {
            source: source("unit-follower"),
            node: Node::Control {
                control: Control::EachObject {
                    input: zone(ZoneKind::Field, 90),
                    binding,
                    order: None,
                    body: body(2, vec![instruction(1, action)]),
                },
            },
        }],
    )])
}

fn batch_game(program: &WellFormedCardProgram, later: i64) -> Game {
    let mut initial = setup(1, json!([]));
    initial["players"]["P1"]["zones"]["hand"] = json!([]);
    initial["players"]["P1"]["zones"]["field"] = json!([
        {"id":"s","card":"unit-follower","state":{"counters":{"test":1}}},
        {"id":"later","card":"unit-follower","state":{"counters":{"test":later}}}
    ]);
    initial["players"]["P2"]["zones"]["field"] = json!([]);
    evolution_linked_movement::loaded(&initial, program)
}

#[test]
fn batch_counter_amounts_read_the_start_state_before_any_holder_changes() {
    let mut game = batch_game(&batch(source_counter()), 3);
    activate(&mut game, 1);
    let view = game.projection(View::Referee).unwrap();
    assert_eq!(view["objects"]["s"]["counters"]["test"], 2);
    assert_eq!(view["objects"]["later"]["counters"]["test"], 4);
}

#[test]
fn batch_counter_amounts_can_read_their_bound_holders() {
    let amount = Expr::Live(Box::new(NatRead::Counter {
        holder: Holder::Object {
            object: ObjectOperand::Bound {
                binding: Binding::new(1, ScopeId(2)),
            },
        },
        kind: CounterKind("test".into()),
    }));
    let mut game = batch_game(&batch(amount), 3);
    activate(&mut game, 1);
    let view = game.projection(View::Referee).unwrap();
    assert_eq!(view["objects"]["s"]["counters"]["test"], 2);
    assert_eq!(view["objects"]["later"]["counters"]["test"], 6);
}

#[test]
fn dynamic_batch_overflow_restores_earlier_holders_and_execution_authority() {
    let mut game = batch_game(&batch(source_counter()), i64::MAX);
    let before = exact_authority(&game);
    assert!(matches!(
        game.activate_internal_card("s", AbilityId(1), PlayerId { seat: 1 }),
        Err(EngineFailure::Invalid(_))
    ));
    assert_eq!(exact_authority(&game), before);
}

fn unloaded() -> Game {
    Game::new(
        catalog(),
        &setup(1, json!([])),
        &Value::Null,
        &Value::Null,
        "counter-admission",
    )
    .unwrap()
}

#[test]
fn counter_amounts_do_not_open_a_new_whole_card_integer_decision() {
    let binding = Binding::new(1, ScopeId(1));
    let program = card(vec![ability(
        1,
        vec![
            integer_choice(20, 1),
            instruction(1, change(CounterOperation::Add {}, Expr::Bound(binding))),
        ],
    )]);
    let mut game = unloaded();
    let before = exact_authority(&game);
    assert!(
        matches!(game.load_internal_card("unit-follower", &program), Err(EngineFailure::Unsupported(message)) if message.contains("whole-card synchronous node"))
    );
    assert_eq!(exact_authority(&game), before);
}

#[test]
fn filtered_hidden_counter_counts_fail_without_changing_authority() {
    let mut amount = count(ZoneKind::Hand);
    let Expr::Live(read) = &mut amount else {
        panic!("fixture structure")
    };
    let NatRead::ZoneCount {
        selector: Selector::Zone { predicate, .. },
    } = read.as_mut()
    else {
        panic!("fixture structure")
    };
    **predicate = Expr::Literal(Bool(false));
    let program = card(vec![ability(
        1,
        vec![instruction(1, change(CounterOperation::Add {}, amount))],
    )]);
    let mut game = position_with_card(1, &program);
    let before = exact_authority(&game);
    assert!(matches!(
        game.activate_internal_card("s", AbilityId(1), PlayerId { seat: 1 }),
        Err(EngineFailure::Unsupported(_))
    ));
    assert_eq!(exact_authority(&game), before);
}

#[test]
fn counter_natural_conditionals_keep_public_composition_and_lazy_evaluation() {
    let condition = Expr::Compute(Box::new(Predicate::CompareNat {
        left: count(ZoneKind::Ex),
        comparison: Comparison::Equal,
        right: Expr::Literal(Nat(0)),
    }));
    let overflow = checked(arithmetic(
        Arithmetic::Add,
        vec![Expr::Literal(Int(i64::MAX)), Expr::Literal(Int(1))],
    ));
    let amount = Expr::Compute(Box::new(NatOperation::Conditional {
        condition,
        then_value: checked(arithmetic(
            Arithmetic::Minimum,
            vec![integer(count(ZoneKind::Hand)), Expr::Literal(Int(2))],
        )),
        else_value: overflow,
    }));
    let program = card(vec![ability(
        1,
        vec![instruction(1, change(CounterOperation::Add {}, amount))],
    )]);
    let mut game = position_with_state(1, &program, &json!({"counters":{"test":1}}));
    let result = activate(&mut game, 1);
    assert!(
        matches!(&result.progress.receipts[&ReceiptId(1)], InstructionOutcome::Counter(event) if event.delta == Int(0))
    );
}

#[test]
fn a_bound_counter_read_does_not_expand_the_existing_move_consumer() {
    let amount = Expr::Live(Box::new(NatRead::Counter {
        holder: Holder::Object {
            object: ObjectOperand::Bound {
                binding: Binding::new(1, ScopeId(2)),
            },
        },
        kind: CounterKind("test".into()),
    }));
    let mut raw = batch(amount).card().clone();
    let Node::Control {
        control: Control::EachObject { body, .. },
    } = &mut raw.abilities[0].node.body.as_mut().unwrap().steps[0].node
    else {
        panic!("counter projection")
    };
    let Node::Instruction { instruction } = &mut body.steps[0].node else {
        panic!("counter instruction")
    };
    let Action::Counter { operation, .. } = &mut instruction.action else {
        panic!("counter action")
    };
    *operation = CounterOperation::Move {
        to: Holder::Object {
            object: ObjectOperand::SourceHolder {},
        },
    };
    let program = WellFormedCardProgram::check(raw).unwrap();
    let mut game = unloaded();
    let before = exact_authority(&game);
    assert!(
        matches!(game.load_internal_card("unit-follower", &program), Err(EngineFailure::Unsupported(message)) if message.contains("private observation"))
    );
    assert_eq!(exact_authority(&game), before);
}

#[test]
fn dynamic_batch_removal_saturates_even_for_a_quantity_above_the_signed_range() {
    let amount = Expr::Compute(Box::new(NatOperation::Conditional {
        condition: Expr::Literal(Bool(true)),
        then_value: Expr::Literal(Nat(u64::MAX)),
        else_value: Expr::Literal(Nat(0)),
    }));
    let mut raw = batch(amount).card().clone();
    let Node::Control {
        control: Control::EachObject { body, .. },
    } = &mut raw.abilities[0].node.body.as_mut().unwrap().steps[0].node
    else {
        panic!("counter projection")
    };
    let Node::Instruction { instruction } = &mut body.steps[0].node else {
        panic!("counter instruction")
    };
    let Action::Counter { operation, .. } = &mut instruction.action else {
        panic!("counter action")
    };
    *operation = CounterOperation::Remove {};
    let program = WellFormedCardProgram::check(raw).unwrap();
    let mut game = batch_game(&program, 3);
    activate(&mut game, 1);
    let view = game.projection(View::Referee).unwrap();
    for holder in ["s", "later"] {
        assert_eq!(view["objects"][holder]["counters"]["test"], 0);
    }
}
