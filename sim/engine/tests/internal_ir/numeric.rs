use super::*;
use sve_engine::game::internal::StatChangeFact;

#[path = "numeric_turn.rs"]
mod turn;

const fn patch(stat: Stat, amount: Expr<Int>) -> CharacteristicPatch {
    CharacteristicPatch::Numeric {
        stat,
        change: NumericChange::Add { amount },
    }
}

pub(super) fn pair(attack: i64, life: i64) -> CharacteristicPatch {
    CharacteristicPatch::Combined {
        patches: vec![
            patch(Stat::Attack, Expr::Literal(Int(attack))),
            patch(Stat::Life, Expr::Literal(Int(life))),
        ],
    }
}

pub(super) fn modify(
    id: u64,
    subjects: Selector,
    patch: CharacteristicPatch,
    end: DurationEnd,
) -> Located<Node> {
    instruction(
        id,
        Action::Modify {
            subjects,
            patch,
            expires: Duration {
                end,
                anchor: TimeAnchor::Installation {},
                usage: None,
                intervals: vec![],
            },
            source: EffectReference::CurrentInstallation {},
        },
    )
}

pub(super) fn buff(id: u64, attack: i64, life: i64) -> Located<Node> {
    modify(
        id,
        zone(ZoneKind::Field, 100_u64.saturating_add(id)),
        pair(attack, life),
        DurationEnd::NoTemporalExpiry {},
    )
}

fn changes(progress: &Progress) -> Vec<&StatChangeFact> {
    progress
        .facts
        .iter()
        .filter_map(|fact| match fact {
            Fact::StatChange(fact) => Some(fact),
            Fact::Draw(_)
            | Fact::Discard(_)
            | Fact::LifeChange(_)
            | Fact::Damage(_)
            | Fact::Movement(_)
            | Fact::Posture(_)
            | Fact::DeckSearched { .. }
            | Fact::Shuffled { .. }
            | Fact::Dice(_)
            | Fact::Fused(_)
            | Fact::DriveGained(_)
            | Fact::Raced(_)
            | Fact::Evolved(_)
            | Fact::Equipped(_)
            | Fact::CardPlayed { .. }
            | Fact::CardResolved { .. }
            | Fact::AbilityPlayed { .. }
            | Fact::DriveTrigger(_)
            | Fact::DriveChecked(_)
            | Fact::Payment { .. }
            | Fact::Declared { .. }
            | Fact::NameDeclared { .. }
            | Fact::AbilityResolved { .. } => None,
        })
        .collect()
}

fn unchanged(game: &mut Game, program: &WellFormedProgram, seat: u32) {
    let before = format!("{game:?}");
    game.execute_internal(program, &source("synthetic"), context(seat))
        .unwrap_err();
    assert_eq!(
        before,
        format!("{game:?}"),
        "failed numeric execution restores complete authority"
    );
}

#[test]
fn combined_add_has_one_fact_per_subject_per_instruction_and_zero_has_none() {
    for seat in [1, 2] {
        let mut game = game(seat, 2);
        let progress = game
            .execute_internal(
                &checked(vec![buff(1, 1, 1), buff(2, -5, 0), buff(3, 0, 0)]),
                &source("synthetic"),
                context(seat),
            )
            .unwrap();
        let facts = changes(&progress);
        assert_eq!(facts.len(), 2);
        assert_eq!(facts[0].event.facets.first.property, Stat::Attack);
        assert_eq!(facts[0].event.facets.first.before, Int(2));
        assert_eq!(facts[0].event.facets.first.after, Int(3));
        assert_eq!(facts[0].event.facets.rest.len(), 1);
        assert_eq!(facts[0].event.facets.rest[0].property, Stat::Life);
        assert_eq!(facts[0].event.facets.rest[0].delta, Int(1));
        assert_eq!(facts[1].event.facets.first.delta, Int(-5));
        assert_eq!(facts[1].event.facets.rest.len(), 0);
        assert_ne!(facts[0].event.commit, facts[1].event.commit);
        assert_ne!(facts[0].effect, facts[1].effect);
        let projection = game.projection(View::Referee).unwrap();
        assert_eq!(projection["objects"]["f"]["power"], -2);
        assert_eq!(projection["objects"]["f"]["hp"], 4);
        assert_eq!(projection["objects"]["f"]["max_hp"], 4);
        for view in [View::P1, View::P2] {
            assert_eq!(game.projection(view).unwrap()["objects"]["f"]["power"], -2);
        }
    }
}

#[test]
fn numeric_effects_survive_save_and_repeated_queries_without_new_events() {
    for seat in [1, 2] {
        let mut game = game(seat, 1);
        game.execute_internal(
            &checked(vec![buff(1, 1, 1)]),
            &source("synthetic"),
            context(seat),
        )
        .unwrap();
        let saved = serde_json::to_value(&game).unwrap();
        let mut restored: Game = serde_json::from_value(saved.clone()).unwrap();
        for _ in 0..3 {
            restored.projection(View::Referee).unwrap();
        }
        assert_eq!(saved, serde_json::to_value(&restored).unwrap());
        let progress = restored
            .execute_internal(
                &checked(vec![buff(2, 2, 2)]),
                &source("synthetic"),
                context(seat),
            )
            .unwrap();
        assert_eq!(changes(&progress).len(), 1);
        assert_eq!(changes(&progress)[0].event.facets.first.before, Int(3));
        assert_eq!(
            restored.projection(View::Referee).unwrap()["objects"]["f"]["power"],
            5
        );
    }
}

#[test]
fn numeric_operands_are_frozen_once_before_any_subject_changes() {
    for seat in [1, 2] {
        let mut position = setup(seat, json!([]));
        let actor = if seat == 1 { "P1" } else { "P2" };
        position["players"][actor]["zones"]["hand"] = json!([]);
        position["players"][actor]["zones"]["field"] = json!([{"id":"s","card":"unit-follower"}]);
        let mut game =
            Game::new(catalog(), &position, &Value::Null, &Value::Null, "frozen").unwrap();
        let read = Expr::Compute(Box::new(IntOperation::InformationOrZero {
            information: NumberRead::Stats {
                object: ObjectView::Current {
                    object: Box::new(ObjectOperand::SourceHolder {}),
                },
                property: Stat::Attack,
                view: CharacteristicView::Effective,
            },
        }));
        let program = checked(vec![modify(
            1,
            zone(ZoneKind::Field, 122),
            CharacteristicPatch::Combined {
                patches: vec![patch(Stat::Attack, read.clone()), patch(Stat::Life, read)],
            },
            DurationEnd::NoTemporalExpiry {},
        )]);
        let progress = game
            .execute_internal(&program, &source("synthetic"), context(seat))
            .unwrap();
        assert_eq!(changes(&progress).len(), 2);
        for id in ["s", "f"] {
            let projection = game.projection(View::Referee).unwrap();
            assert_eq!(projection["objects"][id]["power"], 4);
            assert_eq!(projection["objects"][id]["hp"], 5);
        }
    }
}

#[test]
fn overflow_and_invalid_subject_restore_every_authority_field() {
    for seat in [1, 2] {
        let mut game = game(seat, 2);
        unchanged(
            &mut game,
            &checked(vec![draw(1, 1), buff(2, i64::MAX, 0)]),
            seat,
        );
        unchanged(
            &mut game,
            &checked(vec![
                buff(1, 1, 1),
                modify(
                    2,
                    Selector::Objects {
                        objects: vec![ObjectOperand::SourceHolder {}],
                    },
                    pair(1, 1),
                    DurationEnd::NoTemporalExpiry {},
                ),
            ]),
            seat,
        );
        let mut position = setup(seat, json!([]));
        let opponent = if seat == 1 { "P2" } else { "P1" };
        position["players"][opponent]["zones"]["field"] = json!([]);
        let mut empty =
            Game::new(catalog(), &position, &Value::Null, &Value::Null, "empty").unwrap();
        let progress = empty
            .execute_internal(
                &checked(vec![buff(1, 1, 1)]),
                &source("synthetic"),
                context(seat),
            )
            .unwrap();
        assert_eq!(changes(&progress).len(), 0);
        assert!(matches!(
            &progress.receipts[&ReceiptId(1)],
            InstructionOutcome::Modified { effect: None, .. }
        ));
    }
}

fn opponents_field(scope: u64) -> Selector {
    Selector::Zone {
        players: players(PlayerRelation::Opponents),
        zone: ZoneKind::Field,
        view: SelectionView::Current {},
        binding: Binding::new(9, ScopeId(scope)),
        predicate: Box::new(Expr::Literal(Bool(true))),
    }
}

fn source_attack(view: CharacteristicView) -> Expr<Int> {
    Expr::Compute(Box::new(IntOperation::InformationOrZero {
        information: NumberRead::Stats {
            object: ObjectView::Current {
                object: Box::new(ObjectOperand::SourceHolder {}),
            },
            property: Stat::Attack,
            view,
        },
    }))
}

fn follower_source(seat: u32) -> Game {
    let mut position = setup(seat, json!([]));
    let actor = if seat == 1 { "P1" } else { "P2" };
    position["players"][actor]["zones"]["hand"] = json!([]);
    position["players"][actor]["zones"]["field"] = json!([{"id":"s","card":"unit-follower"}]);
    Game::new(catalog(), &position, &Value::Null, &Value::Null, "source").unwrap()
}

fn run(game: &mut Game, steps: Vec<Located<Node>>, seat: u32) -> Progress {
    game.execute_internal(&checked(steps), &source("synthetic"), context(seat))
        .unwrap()
}

const fn seats(seat: u32) -> (&'static str, &'static str, View) {
    if seat == 1 {
        ("P1", "P2", View::P1)
    } else {
        ("P2", "P1", View::P2)
    }
}

#[test]
fn duplicate_subjects_in_one_instruction_receive_one_addition_and_one_fact() {
    for seat in [1, 2] {
        let mut game = game(seat, 0);
        let target = CaptureRef {
            binding: Binding::new(2, ScopeId(1)),
        };
        let progress = run(
            &mut game,
            vec![
                node(Node::Capture {
                    capture: Capture::Objects {
                        at: CaptureTime::AtResolution { scope: ScopeId(1) },
                        value: zone(ZoneKind::Field, 140),
                        into: target.clone(),
                    },
                }),
                modify(
                    1,
                    Selector::Union {
                        sets: vec![
                            zone(ZoneKind::Field, 141),
                            zone(ZoneKind::Field, 142),
                            Selector::Captured { reference: target },
                        ],
                    },
                    pair(1, 1),
                    DurationEnd::NoTemporalExpiry {},
                ),
            ],
            seat,
        );
        let facts = changes(&progress);
        assert_eq!(facts.len(), 1);
        assert_eq!(facts[0].event.facets.first.after, Int(3));
        assert_eq!(facts[0].event.facets.rest[0].after, Int(4));
        assert!(matches!(
            &progress.receipts[&ReceiptId(1)],
            InstructionOutcome::Modified { effect: Some(_), subjects } if subjects.len() == 1
        ));
        let projection = game.projection(View::Referee).unwrap();
        assert_eq!(projection["objects"]["f"]["power"], 3);
        assert_eq!(projection["objects"]["f"]["hp"], 4);
    }
}

#[test]
fn observations_mark_live_numeric_layers_without_internal_state() {
    for seat in [1, 2] {
        let (_, _, view) = seats(seat);
        let mut game = game(seat, 1);
        let packet = game.projection(view).unwrap();
        assert!(
            packet["semantic_state"]
                .get("typed_numeric_layers")
                .is_none()
        );
        run(&mut game, vec![buff(2, 1, 1)], seat);
        for view in [View::P1, View::P2, View::Referee] {
            let packet = game.projection(view).unwrap();
            assert_eq!(packet["semantic_state"]["typed_numeric_layers"], true);
            let text = packet.to_string();
            assert!(!text.contains("ir_numeric") && !text.contains("end_resolution"));
        }
    }
}

#[test]
fn effective_source_reads_follow_earlier_instructions_and_reject_stale_or_other_views() {
    for seat in [1, 2] {
        let mut game = follower_source(seat);
        run(
            &mut game,
            vec![
                modify(
                    1,
                    Selector::Objects {
                        objects: vec![ObjectOperand::SourceHolder {}],
                    },
                    patch(Stat::Attack, Expr::Literal(Int(1))),
                    DurationEnd::NoTemporalExpiry {},
                ),
                modify(
                    2,
                    opponents_field(180),
                    patch(Stat::Attack, source_attack(CharacteristicView::Effective)),
                    DurationEnd::NoTemporalExpiry {},
                ),
            ],
            seat,
        );
        let projection = game.projection(View::Referee).unwrap();
        assert_eq!(projection["objects"]["s"]["power"], 3);
        assert_eq!(projection["objects"]["f"]["power"], 5);
        unchanged(
            &mut follower_source(seat),
            &checked(vec![
                movement::put(
                    1,
                    Selector::Objects {
                        objects: vec![ObjectOperand::SourceHolder {}],
                    },
                    OwnerZone::Cemetery,
                ),
                modify(
                    2,
                    opponents_field(181),
                    patch(Stat::Attack, source_attack(CharacteristicView::Effective)),
                    DurationEnd::NoTemporalExpiry {},
                ),
            ]),
            seat,
        );
        let cost = Expr::Compute(Box::new(IntOperation::InformationOrZero {
            information: NumberRead::Cost {
                object: ObjectView::Current {
                    object: Box::new(ObjectOperand::SourceHolder {}),
                },
                view: CharacteristicView::Original,
            },
        }));
        for read in [source_attack(CharacteristicView::Original), cost] {
            let program = checked(vec![node(Node::Control {
                control: Control::If {
                    condition: Expr::Literal(Bool(false)),
                    then_body: body(
                        2,
                        vec![modify(
                            2,
                            opponents_field(182),
                            patch(Stat::Attack, read),
                            DurationEnd::NoTemporalExpiry {},
                        )],
                    ),
                    else_body: None,
                },
            })]);
            unchanged(&mut follower_source(seat), &program, seat);
        }
    }
}

#[path = "numeric_set.rs"]
mod set;

#[path = "numeric_resolution.rs"]
mod resolution;

#[path = "numeric_plan.rs"]
mod plans;
