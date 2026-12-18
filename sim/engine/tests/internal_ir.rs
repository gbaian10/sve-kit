//! Authority-only regressions. Printed ability fragments carry no production source admission.

#![allow(
    clippy::panic,
    clippy::wildcard_enum_match_arm,
    reason = "Fixture assertions can panic and pattern checks only handle the expected variants."
)]
#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::default_numeric_fallback,
    clippy::shadow_unrelated,
    reason = "Synthetic fixtures are literal JSON whose errors fail tests; repeated authority snapshots are independently compared."
)]

extern crate alloc;

#[path = "support/history_fixture.rs"]
mod history_fixture;
use alloc::sync::Arc;
use serde_json::{Value, json};
use sve_engine::battle::BattleReferences;
use sve_engine::catalog::Catalog;
use sve_engine::game::internal::{Answer, Context, Fact, InstructionOutcome, Progress};
use sve_engine::game::{Game, View};
use sve_engine::ir::*;

#[path = "support/board_fixture.rs"]
mod board_fixture;

#[path = "support/board_fixtures.rs"]
mod board_fixtures;

#[path = "support/payment_fixtures.rs"]
mod payment_fixtures;

#[path = "support/rule_fixtures.rs"]
mod rule_fixtures;

#[path = "support/repository.rs"]
mod repository;

#[path = "internal_ir/battle_costs.rs"]
mod battle_costs;

#[path = "internal_ir/allocation.rs"]
mod allocation;
#[path = "internal_ir/basic_actions.rs"]
mod basic_actions;
#[path = "internal_ir/card.rs"]
mod card;
use card::pass_quick;
#[path = "internal_ir/cost.rs"]
mod cost;
#[path = "internal_ir/cost_observation.rs"]
mod cost_observation;
#[path = "internal_ir/damage.rs"]
mod damage;
#[path = "internal_ir/effect_observation.rs"]
mod effect_observation;
#[path = "internal_ir/life.rs"]
mod life;
#[path = "internal_ir/pilot.rs"]
mod pilot;
#[path = "internal_ir/player_observation.rs"]
mod player_observation;
#[path = "internal_ir/rule_observation.rs"]
mod rule_observation;

#[path = "internal_ir/next_damage.rs"]
mod next_damage;
#[path = "internal_ir/numeric.rs"]
mod numeric;
#[path = "internal_ir/ordering.rs"]
mod ordering;
#[path = "internal_ir/posture.rs"]
mod posture;
#[path = "internal_ir/projections.rs"]
mod projections;
#[path = "internal_ir/shuffle.rs"]
mod shuffle;
#[path = "internal_ir/transactions.rs"]
mod transactions;

#[path = "internal_ir/scheduled_turn.rs"]
mod scheduled_turn;
#[path = "internal_ir/terminal.rs"]
mod terminal;

#[path = "internal_ir/player_host.rs"]
mod player_host;
#[path = "internal_ir/player_pipeline.rs"]
mod player_pipeline;

#[path = "internal_ir/player_events.rs"]
mod player_events;

#[path = "internal_ir/player_closing.rs"]
mod player_closing;

#[path = "internal_ir/search.rs"]
mod search;

fn source(card: &str) -> SourceSpan {
    history_fixture::source(card)
}
fn node(node: Node) -> Located<Node> {
    history_fixture::node(node)
}
const fn body(scope: u64, steps: Vec<Located<Node>>) -> Program {
    history_fixture::body(scope, steps)
}
fn checked(steps: Vec<Located<Node>>) -> WellFormedProgram {
    WellFormedProgram::check(body(1, steps)).unwrap()
}
fn context(seat: u32) -> Context {
    history_fixture::context(seat)
}
fn instruction(id: u64, action: Action) -> Located<Node> {
    history_fixture::instruction(id, action)
}
fn draw(id: u64, count: i64) -> Located<Node> {
    draw_value(id, Expr::Literal(Int(count)))
}
fn draw_value(id: u64, count: Expr<Int>) -> Located<Node> {
    instruction(
        id,
        Action::Draw {
            player: PlayerRef::Controller {},
            count,
            mode: StepwiseMode::Exact,
        },
    )
}
fn up_to(id: u64, count: i64) -> Located<Node> {
    instruction(
        id,
        Action::Draw {
            player: PlayerRef::Controller {},
            count: Expr::Literal(Int(count)),
            mode: StepwiseMode::UpToStepwise {
                decision: Box::new(StepwiseDecision {
                    id: DecisionId(id),
                    actor: PlayerRef::Controller {},
                    visibility: Visibility::Only {
                        players: PlayerSet {
                            cardinality: Cardinality {
                                minimum: Nat(1),
                                maximum: Some(Nat(1)),
                            },
                            ..players(PlayerRelation::SelfPlayer)
                        },
                    },
                    timing: StepwiseTiming::BeforeDraw,
                }),
            },
        },
    )
}
const fn players(relation: PlayerRelation) -> PlayerSet {
    PlayerSet {
        relation,
        relative_to: PlayerRef::Controller {},
        cardinality: Cardinality {
            minimum: Nat(0),
            maximum: None,
        },
        text_quantifier: TextQuantifier::All,
    }
}
fn zone(kind: ZoneKind, scope: u64) -> Selector {
    Selector::Zone {
        players: players(PlayerRelation::All),
        zone: kind,
        view: SelectionView::Current {},
        binding: Binding::new(9, ScopeId(scope)),
        predicate: Box::new(Expr::Literal(Bool(true))),
    }
}
fn recipients() -> RecipientSet {
    RecipientSet::Union {
        sets: vec![
            RecipientSet::Leaders {
                players: players(PlayerRelation::Opponents),
            },
            RecipientSet::Objects {
                objects: zone(ZoneKind::Field, 99),
            },
        ],
    }
}
fn damage(id: u64, recipients: RecipientSet, amount: i64) -> Located<Node> {
    instruction(
        id,
        Action::Damage {
            recipients,
            amount: DamageAmount::Uniform {
                amount: Expr::Literal(Int(amount)),
            },
            flags: DamageFlags::Ability,
            source: ObjectView::Current {
                object: Box::new(ObjectOperand::SourceHolder {}),
            },
            batch: BatchPolicy::Instruction {},
        },
    )
}
fn setup(seat: u32, deck: Value) -> Value {
    board_fixtures::setup(seat, deck)
}
fn catalog() -> Arc<Catalog> {
    board_fixtures::catalog().unwrap()
}
fn catalog_documents(cost: &Value) -> (String, String, String) {
    board_fixtures::catalog_documents(cost)
}
fn catalog_with_cost(cost: &Value) -> Arc<Catalog> {
    board_fixtures::catalog_with_cost(cost).unwrap()
}

fn game(seat: u32, count: usize) -> Game {
    let deck = (0..count)
        .map(|index| json!({"id":format!("d{index}"),"card":"unit-follower"}))
        .collect::<Vec<_>>();
    Game::new(
        catalog(),
        &setup(seat, json!(deck)),
        &Value::Null,
        &Value::Null,
        "D1-seed",
    )
    .unwrap()
}
fn cards(outcome: &Progress, id: u64, requested: i64, actual: u64) {
    assert_eq!(
        outcome.receipts.get(&ReceiptId(id)),
        Some(&InstructionOutcome::Cards(CardQuantityOutcome {
            requested: Int(requested),
            actual: Nat(actual)
        })),
        "draw receipt {id}"
    );
}
fn exact_authority(game: &Game) -> String {
    board_fixtures::exact_authority(game)
}
fn capture_int(slot: u64, value: Expr<Int>) -> Located<Node> {
    node(Node::Capture {
        capture: Capture::Integer {
            at: CaptureTime::AtResolution { scope: ScopeId(1) },
            value,
            into: CaptureRef {
                binding: Binding::new(slot, ScopeId(1)),
            },
        },
    })
}

#[test]
fn new_private_hand_slots_have_no_opponent_identity() {
    for seat in [1, 2] {
        let mut game = game(seat, 2);
        game.execute_internal(
            &checked(vec![draw(1, 2)]),
            &source("synthetic"),
            context(seat),
        )
        .unwrap();
        let (own, opponent, actor) = if seat == 1 {
            (View::P1, View::P2, "P1")
        } else {
            (View::P2, View::P1, "P2")
        };
        let own = game.projection(own).unwrap();
        let other = game.projection(opponent).unwrap();
        assert_eq!(own[actor]["hand_count"], 3);
        for id in ["d0", "d1"] {
            assert!(own["objects"].get(id).is_some());
            assert!(other["objects"].get(id).is_none());
            assert!(
                !other[actor]["hand"]
                    .as_array()
                    .unwrap()
                    .contains(&json!(id))
            );
        }
    }
}

#[test]
fn before_draw_occurrences_stop_and_reject_stale_actor_and_payload_atomically() {
    for seat in [1, 2] {
        let mut game = game(seat, 3);
        let first = game
            .execute_internal(
                &checked(vec![up_to(1, 3), draw(2, 0)]),
                &source("synthetic"),
                context(seat),
            )
            .unwrap();
        assert!(!first.complete && first.facts.is_empty());
        let actor = PlayerId { seat };
        let view = if seat == 1 { View::P1 } else { View::P2 };
        let other_view = if seat == 1 { View::P2 } else { View::P1 };
        let first = game.internal_decision(view).unwrap();
        assert!(game.internal_decision(other_view).is_none());
        assert!(game.projection(other_view).unwrap()["awaiting"].is_null());
        serde_json::to_value(&game).unwrap_err();
        game.digest().unwrap_err();
        for answer in [
            Answer::Integer(Nat(0)),
            Answer::Stepwise(StepwiseAnswer::Continue),
        ] {
            let before = exact_authority(&game);
            let wrong = if matches!(answer, Answer::Integer(_)) {
                actor
            } else {
                PlayerId {
                    seat: if seat == 1 { 2 } else { 1 },
                }
            };
            game.answer_internal(wrong, first.token, answer)
                .unwrap_err();
            assert_eq!(exact_authority(&game), before);
        }
        let before = exact_authority(&game);
        game.internal_rule_action(&json!({"do":"end-phase"}))
            .unwrap_err();
        assert_eq!(exact_authority(&game), before);
        let next = game
            .answer_internal(
                actor,
                first.token,
                Answer::Stepwise(StepwiseAnswer::Continue),
            )
            .unwrap();
        assert_eq!(next.facts.len(), 1);
        let second = game.internal_decision(view).unwrap();
        assert_ne!(first.token, second.token);
        let before = exact_authority(&game);
        game.answer_internal(
            actor,
            first.token,
            Answer::Stepwise(StepwiseAnswer::Continue),
        )
        .unwrap_err();
        assert_eq!(exact_authority(&game), before);
        let final_result = game
            .answer_internal(actor, second.token, Answer::Stepwise(StepwiseAnswer::Stop))
            .unwrap();
        cards(&final_result, 1, 3, 1);
        cards(&final_result, 2, 0, 0);
        assert!(final_result.complete);
        assert!(game.internal_decision(view).is_none());
        let before = exact_authority(&game);
        game.answer_internal(actor, second.token, Answer::Stepwise(StepwiseAnswer::Stop))
            .unwrap_err();
        assert_eq!(exact_authority(&game), before);
    }
}

#[test]
fn stepwise_zero_negative_stop_first_and_empty_attempts() {
    for count in [-3, 0, 1, 3] {
        let mut game = game(1, 0);
        let result = game
            .execute_internal(
                &checked(vec![up_to(1, count)]),
                &source("synthetic"),
                context(1),
            )
            .unwrap();
        if count <= 0 {
            cards(&result, 1, count, 0);
            assert!(result.complete);
            continue;
        }
        for _ in 0..count {
            assert_ne!(
                game.projection(View::Referee).unwrap()["game"]["ended"],
                true
            );
            let question = game.internal_decision(View::P1).unwrap();
            game.answer_internal(
                PlayerId { seat: 1 },
                question.token,
                Answer::Stepwise(StepwiseAnswer::Continue),
            )
            .unwrap();
        }
        assert_eq!(
            game.projection(View::Referee).unwrap()["game"]["ended"],
            true
        );
    }
    let mut game = game(1, 3);
    game.execute_internal(
        &checked(vec![up_to(1, 3)]),
        &source("synthetic"),
        context(1),
    )
    .unwrap();
    let question = game.internal_decision(View::P1).unwrap();
    let result = game
        .answer_internal(
            PlayerId { seat: 1 },
            question.token,
            Answer::Stepwise(StepwiseAnswer::Stop),
        )
        .unwrap();
    cards(&result, 1, 3, 0);
    assert_eq!(result.facts, Vec::<Fact>::new());
}

#[test]
fn dead_arms_costs_hidden_reads_and_unsupported_requirements_reject_whole_body() {
    let unsupported = instruction(
        2,
        Action::Resource {
            player: PlayerRef::Controller {},
            resource: Resource::Sep,
            operation: ResourceOperation::Add,
            amount: Expr::Literal(Int(1)),
        },
    );
    let programs = [
        checked(vec![draw(1, 1), unsupported.clone()]),
        checked(vec![
            draw(1, 1),
            node(Node::Control {
                control: Control::If {
                    condition: Expr::Literal(Bool(false)),
                    then_body: body(2, vec![unsupported.clone()]),
                    else_body: None,
                },
            }),
        ]),
        checked(vec![
            draw(1, 1),
            damage(
                2,
                RecipientSet::Objects {
                    objects: zone(ZoneKind::Deck, 90),
                },
                2,
            ),
        ]),
        checked(vec![
            draw(1, 1),
            node(Node::Control {
                control: Control::Repeat {
                    body: RepeatBody::Program {
                        body: body(3, vec![unsupported]),
                    },
                    termination: Termination::Count {
                        count: Expr::Literal(Nat(1)),
                    },
                    check: IterationCheck::BeforeIteration,
                    scope: ScopeId(2),
                    receipts: vec![],
                },
            }),
        ]),
        checked(vec![
            draw(1, 1),
            integer_choice_within(
                2,
                1,
                Cardinality {
                    minimum: Nat(0),
                    maximum: None,
                },
            ),
        ]),
    ];
    for (case, program) in programs.into_iter().enumerate() {
        let mut game = game(1, 3);
        let before = exact_authority(&game);
        let result = game.execute_internal(&program, &source("synthetic"), context(1));
        assert!(result.is_err(), "unadmitted case {case} must reject");
        assert_eq!(exact_authority(&game), before);
    }
}

#[test]
fn capture_freezes_public_live_values_while_later_reads_observe_damage() {
    let live = Expr::Live(Box::new(IntRead::PlayerResource {
        player: PlayerRef::Controller {},
        property: PlayerResource::Life,
    }));
    let mut game = game(1, 5);
    let program = checked(vec![
        capture_int(1, live.clone()),
        damage(
            1,
            RecipientSet::Leaders {
                players: players(PlayerRelation::SelfPlayer),
            },
            18,
        ),
        draw_value(
            2,
            Expr::Captured(CaptureRef {
                binding: Binding::new(1, ScopeId(1)),
            }),
        ),
        draw_value(3, live),
    ]);
    let result = game
        .execute_internal(&program, &source("synthetic"), context(1))
        .unwrap();
    cards(&result, 2, 20, 5);
    cards(&result, 3, 2, 0);
}

fn integer_choice(id: u64, scope: u64) -> Located<Node> {
    integer_choice_within(
        id,
        scope,
        Cardinality {
            minimum: Nat(0),
            maximum: Some(Nat(2)),
        },
    )
}
fn integer_choice_within(id: u64, scope: u64, bounds: Cardinality) -> Located<Node> {
    node(Node::Decision {
        decision: Decision {
            id: DecisionId(id),
            captures: vec![],
            actor: PlayerRef::Controller {},
            domain: ChoiceDomain::Integer {
                cardinality: bounds,
                binding: Binding::new(1, ScopeId(scope)),
            },
            kind: DecisionKind::ResolutionChoice {
                may: Declinable::Required,
                cardinality: bounds,
                precondition: None,
            },
            visibility: Visibility::Public {},
        },
    })
}
fn signed_binding(scope: u64) -> Expr<Int> {
    Expr::Compute(Box::new(IntOperation::FromNat {
        value: Expr::Bound(Binding::new(1, ScopeId(scope))),
    }))
}

#[test]
fn equal_numeric_binding_slots_in_distinct_scopes_do_not_alias() {
    let mut game = game(1, 5);
    let program = checked(vec![
        integer_choice(1, 1),
        node(Node::Control {
            control: Control::Sequence {
                body: body(
                    2,
                    vec![integer_choice(2, 2), draw_value(1, signed_binding(2))],
                ),
            },
        }),
        draw_value(2, signed_binding(1)),
    ]);
    game.execute_internal(&program, &source("synthetic"), context(1))
        .unwrap();
    let first = game.internal_decision(View::P1).unwrap();
    let before = exact_authority(&game);
    game.answer_internal(PlayerId { seat: 1 }, first.token, Answer::Integer(Nat(3)))
        .unwrap_err();
    assert_eq!(exact_authority(&game), before);
    game.answer_internal(PlayerId { seat: 1 }, first.token, Answer::Integer(Nat(1)))
        .unwrap();
    let second = game.internal_decision(View::P1).unwrap();
    let result = game
        .answer_internal(PlayerId { seat: 1 }, second.token, Answer::Integer(Nat(2)))
        .unwrap();
    cards(&result, 1, 2, 2);
    cards(&result, 2, 1, 1);
}

#[test]
fn quantity_receipts_feed_if_and_later_draws() {
    let actual = Expr::Frozen(Box::new(NatFrozen::ReceiptActual {
        receipt: MeasuredReceipt::Cards {
            receipt: ReceiptReference::new(ReceiptId(1)),
        },
    }));
    let condition = Expr::Compute(Box::new(Predicate::CompareNat {
        left: actual.clone(),
        comparison: Comparison::Equal,
        right: Expr::Literal(Nat(1)),
    }));
    let mut game = game(1, 3);
    let result = game
        .execute_internal(
            &checked(vec![
                draw(1, 1),
                node(Node::Control {
                    control: Control::If {
                        condition,
                        then_body: body(
                            2,
                            vec![draw_value(
                                2,
                                Expr::Compute(Box::new(IntOperation::FromNat { value: actual })),
                            )],
                        ),
                        else_body: Some(body(3, vec![draw(3, 0)])),
                    },
                }),
            ]),
            &source("synthetic"),
            context(1),
        )
        .unwrap();
    cards(&result, 2, 1, 1);
    assert!(!result.receipts.contains_key(&ReceiptId(3)));
}

#[test]
fn stale_source_wrong_controller_and_busy_entry_reject_before_mutation() {
    let mut game = game(1, 3);
    for context in [
        Context {
            generation: Generation(1),
            ..context(1)
        },
        context(2),
        Context {
            controller: PlayerId { seat: 3 },
            ..context(1)
        },
    ] {
        let before = exact_authority(&game);
        game.execute_internal(&checked(vec![draw(1, 1)]), &source("synthetic"), context)
            .unwrap_err();
        assert_eq!(exact_authority(&game), before);
    }
    game.execute_internal(
        &checked(vec![up_to(1, 2)]),
        &source("synthetic"),
        context(1),
    )
    .unwrap();
    let before = exact_authority(&game);
    game.execute_internal(&checked(vec![draw(1, 1)]), &source("synthetic"), context(1))
        .unwrap_err();
    assert_eq!(exact_authority(&game), before);
}

#[test]
fn typed_object_identities_survive_saves_and_are_never_reassigned() {
    let field = || RecipientSet::Objects {
        objects: zone(ZoneKind::Field, 99),
    };
    let mut game = game(1, 3);
    let first = game
        .execute_internal(
            &checked(vec![draw(1, 1), damage(2, field(), 1)]),
            &source("synthetic"),
            context(1),
        )
        .unwrap();
    let [Fact::Draw(drawn), Fact::Damage(hit)] = first.facts.as_slice() else {
        panic!("draw then damage facts");
    };
    let mut saved = serde_json::to_value(&game).unwrap();
    // A later prototype object, such as a token, may sort before every existing key.
    let mut created = saved["state"]["objects"]["f"].clone();
    created["id"] = json!("a");
    saved["state"]["objects"]["a"] = created;
    saved["state"]["players"]["P2"]["zones"]["field"]
        .as_array_mut()
        .unwrap()
        .push(json!("a"));
    let mut game: Game = serde_json::from_value(saved).unwrap();
    let second = game
        .execute_internal(
            &checked(vec![damage(1, field(), 1)]),
            &source("synthetic"),
            context(1),
        )
        .unwrap();
    let [Fact::Damage(old), Fact::Damage(new)] = second.facts.as_slice() else {
        panic!("two damage facts");
    };
    assert_eq!(old.recipient, hit.recipient);
    let RuntimeDamageRecipient::Object { object: new } = new.recipient else {
        panic!("object recipient");
    };
    let RuntimeDamageRecipient::Object { object: old } = old.recipient else {
        panic!("object recipient");
    };
    assert!(new.id != drawn.object.id && new.id != old.id);
}

#[test]
fn admitted_predicates_choose_the_correct_arm_both_seats() {
    for seat in [1, 2] {
        let mut predicates = vec![
            Expr::Compute(Box::new(Predicate::And {
                predicates: vec![Expr::Literal(Bool(true)), Expr::Literal(Bool(true))],
            })),
            Expr::Compute(Box::new(Predicate::Or {
                predicates: vec![Expr::Literal(Bool(false)), Expr::Literal(Bool(true))],
            })),
            Expr::Compute(Box::new(Predicate::Not {
                predicate: Expr::Literal(Bool(false)),
            })),
            Expr::Compute(Box::new(Predicate::Exists {
                objects: zone(ZoneKind::Field, 99),
            })),
        ];
        for (comparison, left, right) in [
            (Comparison::Equal, 2, 2),
            (Comparison::NotEqual, 2, 1),
            (Comparison::Less, 1, 2),
            (Comparison::LessEqual, 2, 2),
            (Comparison::Greater, 2, 1),
            (Comparison::GreaterEqual, 2, 2),
        ] {
            predicates.push(Expr::Compute(Box::new(Predicate::CompareInt {
                left: Expr::Literal(Int(left)),
                comparison,
                right: Expr::Literal(Int(right)),
            })));
            predicates.push(Expr::Compute(Box::new(Predicate::CompareNat {
                left: Expr::Literal(Nat(u64::try_from(left).unwrap())),
                comparison,
                right: Expr::Literal(Nat(u64::try_from(right).unwrap())),
            })));
        }
        for predicate in predicates {
            let mut game = game(seat, 3);
            let result = game
                .execute_internal(
                    &checked(vec![node(Node::Control {
                        control: Control::If {
                            condition: predicate,
                            then_body: body(2, vec![draw(1, 1)]),
                            else_body: Some(body(3, vec![draw(2, 2)])),
                        },
                    })]),
                    &source("synthetic"),
                    context(seat),
                )
                .unwrap();
            cards(&result, 1, 1, 1);
            assert!(!result.receipts.contains_key(&ReceiptId(2)));
        }
    }
}

#[test]
fn natural_boolean_and_object_captures_preserve_typed_values_both_seats() {
    for seat in [1, 2] {
        let natural = Binding::new(1, ScopeId(1));
        let boolean = Binding::new(2, ScopeId(1));
        let objects = Binding::new(3, ScopeId(1));
        let mut game = game(seat, 3);
        let steps = vec![
            node(Node::Capture {
                capture: Capture::Natural {
                    at: CaptureTime::AtResolution { scope: ScopeId(1) },
                    value: Expr::Literal(Nat(2)),
                    into: CaptureRef { binding: natural },
                },
            }),
            node(Node::Capture {
                capture: Capture::Boolean {
                    at: CaptureTime::AtResolution { scope: ScopeId(1) },
                    value: Expr::Literal(Bool(true)),
                    into: CaptureRef { binding: boolean },
                },
            }),
            node(Node::Capture {
                capture: Capture::Objects {
                    at: CaptureTime::AtResolution { scope: ScopeId(1) },
                    value: zone(ZoneKind::Field, 99),
                    into: CaptureRef { binding: objects },
                },
            }),
            node(Node::Control {
                control: Control::If {
                    condition: Expr::Captured(CaptureRef { binding: boolean }),
                    then_body: body(
                        2,
                        vec![draw_value(
                            1,
                            Expr::Compute(Box::new(IntOperation::FromNat {
                                value: Expr::Captured(CaptureRef { binding: natural }),
                            })),
                        )],
                    ),
                    else_body: None,
                },
            }),
            damage(
                2,
                RecipientSet::Objects {
                    objects: Selector::Captured {
                        reference: CaptureRef { binding: objects },
                    },
                },
                2,
            ),
        ];
        let result = game
            .execute_internal(&checked(steps), &source("synthetic"), context(seat))
            .unwrap();
        cards(&result, 1, 2, 2);
        assert_eq!(result.facts.len(), 3);
        assert_eq!(
            result.receipts.get(&ReceiptId(2)),
            Some(&InstructionOutcome::Damage(DamageQuantityOutcome {
                requested: Int(2),
                actual: Nat(2)
            }))
        );
    }
}

#[test]
fn owner_active_singleton_and_all_leaders_resolve_their_actual_players() {
    for seat in [1, 2] {
        for player in [
            PlayerRef::Owner {},
            PlayerRef::Active {},
            PlayerRef::RequireOne {
                players: Box::new(PlayerSet {
                    cardinality: Cardinality {
                        minimum: Nat(1),
                        maximum: Some(Nat(1)),
                    },
                    ..players(PlayerRelation::Opponents)
                }),
            },
        ] {
            let actor = if seat == 1 { "P1" } else { "P2" };
            let other = if seat == 1 { "P2" } else { "P1" };
            let opponent = if seat == 1 { 2 } else { 1 };
            let mut position = setup(seat, json!([{"id":"d","card":"unit-follower"}]));
            position["players"][other]["zones"]["deck"] =
                json!([{"id":"other","card":"unit-follower"}]);
            position["players"][actor]["zones"]["hand"][0]["owner"] = json!(other);
            let expected = if matches!(player, PlayerRef::Active {}) {
                1
            } else {
                opponent
            };
            let mut step = instruction(
                1,
                Action::Draw {
                    player: player.clone(),
                    count: Expr::Literal(Int(1)),
                    mode: StepwiseMode::Exact,
                },
            );
            if let Node::Instruction { instruction } = &mut step.node {
                instruction.actor = player;
            }
            let mut game =
                Game::new(catalog(), &position, &Value::Null, &Value::Null, "roles").unwrap();
            let result = game
                .execute_internal(&checked(vec![step]), &source("synthetic"), context(seat))
                .unwrap();
            let [Fact::Draw(event)] = result.facts.as_slice() else {
                panic!("one successful draw");
            };
            assert_eq!(event.player, PlayerId { seat: expected });
        }
        let mut game = game(seat, 1);
        let result = game
            .execute_internal(
                &checked(vec![damage(
                    1,
                    RecipientSet::Leaders {
                        players: players(PlayerRelation::All),
                    },
                    1,
                )]),
                &source("synthetic"),
                context(seat),
            )
            .unwrap();
        assert_eq!(result.facts.len(), 2);
    }
}

#[test]
fn explicit_object_and_leader_recipients_deduplicate_source_generations() {
    for seat in [1, 2] {
        let actor = if seat == 1 { "P1" } else { "P2" };
        let mut position = setup(seat, json!([]));
        position["players"][actor]["zones"]["hand"] = json!([]);
        position["players"][actor]["zones"]["field"] = json!([{"id":"s","card":"unit-follower"}]);
        let recipients = RecipientSet::Union {
            sets: vec![
                RecipientSet::Objects {
                    objects: Selector::Objects {
                        objects: vec![
                            ObjectOperand::SourceHolder {},
                            ObjectOperand::SourceHolder {},
                        ],
                    },
                },
                RecipientSet::Explicit {
                    recipients: vec![
                        DamageRecipient::Object {
                            object: ObjectOperand::SourceHolder {},
                        },
                        DamageRecipient::Leader {
                            player: PlayerRef::Controller {},
                        },
                    ],
                },
            ],
        };
        let mut game =
            Game::new(catalog(), &position, &Value::Null, &Value::Null, "explicit").unwrap();
        let result = game
            .execute_internal(
                &checked(vec![damage(1, recipients, 1)]),
                &source("synthetic"),
                context(seat),
            )
            .unwrap();
        assert_eq!(result.facts.len(), 2);
        assert_eq!(
            result.receipts.get(&ReceiptId(1)),
            Some(&InstructionOutcome::Damage(DamageQuantityOutcome {
                requested: Int(2),
                actual: Nat(2)
            }))
        );
    }
}

#[path = "internal_ir/movement.rs"]
mod movement;

#[path = "internal_ir/crimson.rs"]
mod crimson;

/// Identity-only references for the original one-face synthetic catalogue.
fn base_references() -> sve_engine::Result<BattleReferences> {
    use sve_battle_contract::{CardRef, Nat};
    use sve_engine::EngineFailure;
    use sve_engine::battle::{PrintingFaceIdentity, ReferenceInput};
    let snapshot = base_snapshot();
    let faces = [
        ("unit-follower", "printing-follower"),
        ("unit-spell", "printing-spell"),
        ("unit-amulet", "printing-amulet"),
    ]
    .into_iter()
    .map(|(number, printing)| PrintingFaceIdentity {
        card_no: number.into(),
        native_face: 0,
        card: CardRef {
            printing_id: printing.into(),
            face: Nat::ZERO,
        },
    })
    .collect();
    let catalog = base_catalog()?;
    BattleReferences::new(
        &catalog,
        ReferenceInput {
            region: "jp".into(),
            snapshot_sha256: rule_fixtures::hash(snapshot.as_bytes()),
            faces,
            wording: None,
            rules: None,
        },
    )
    .map_err(|error| EngineFailure::Invalid(error.to_string()))
}

fn base_catalog() -> sve_engine::Result<Arc<Catalog>> {
    board_fixture::catalog_for(&base_snapshot()).map(Arc::new)
}

fn base_snapshot() -> String {
    let (snapshot, _, _) = catalog_documents(&json!("1"));
    snapshot
        .lines()
        .map(|line| {
            let mut row: Value = serde_json::from_str(line).unwrap();
            if row["number"] == "unit-follower" {
                row["faces"][0]["title"] = json!("synthetic-title");
            }
            row.to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}
