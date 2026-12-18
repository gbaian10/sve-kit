use super::*;

fn game(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "attack-restrictions",
    )
    .unwrap()
}

fn position(number: &str, foes: u8) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"source","card":number}]);
    initial["players"]["P2"]["zones"]["field"] = json!(
        (0..foes)
            .map(|i| json!({"id":format!("enemy-{i}"),"card":"BP01-037","state":{"acted":true}}))
            .collect::<Vec<_>>()
    );
    initial
}

fn attack(game: &mut Game, attacker: &str, target: &str) -> String {
    game.internal_rule_action(&json!({"do":"attack","attacker":attacker,"target":target}))
        .unwrap()
        .outcome
}

#[test]
fn bp01_088_cannot_attack_either_target_and_loses_the_restriction_when_silenced() {
    for silenced in [false, true] {
        for target in ["P2.leader", "enemy-0"] {
            let mut initial = position("BP01-088", 1);
            initial["players"]["P1"]["zones"]["field"][0]["state"] = json!({"silenced":silenced});
            let mut game = game(&initial);
            assert_eq!(
                attack(&mut game, "source", target),
                if silenced {
                    "resolved"
                } else {
                    "cannot-attack"
                },
                "the printed attack prohibition ends when the ability is lost"
            );
        }
    }
}

#[test]
fn bp02_107_all_printings_count_opposing_followers_and_only_lock_leader_attacks() {
    for number in ["BP02-107", "BP02-SL20", "PR-049"] {
        for count in [1, 2] {
            for target in ["P2.leader", "enemy-0"] {
                let mut game = game(&position(number, count));
                assert_eq!(
                    attack(&mut game, "source", target),
                    if count == 2 && target == "P2.leader" {
                        "cannot-attack"
                    } else {
                        "resolved"
                    },
                    "two opposing followers forbid only the leader attack"
                );
            }
        }
    }
}

#[test]
fn conditional_leader_restriction_recomputes_after_opposing_followers_leave() {
    let mut game = with_producer(
        &position("BP02-107", 2),
        Action::Move {
            objects: Selector::Zone {
                players: PlayerSet {
                    relation: PlayerRelation::Opponents,
                    relative_to: PlayerRef::Controller {},
                    cardinality: Cardinality {
                        minimum: Nat(0),
                        maximum: None,
                    },
                    text_quantifier: TextQuantifier::All,
                },
                zone: ZoneKind::Field,
                view: SelectionView::Current {},
                binding: Binding::new(80, ScopeId(1)),
                predicate: Box::new(Expr::Literal(Bool(true))),
            },
            movement: MoveSpec {
                to: MoveDestination::Owners {
                    zone: OwnerZone::Hand,
                },
                initial_posture: None,
                entry_effects: vec![],
                position: None,
                order: None,
            },
            reason: MoveReason::Put,
        },
    );
    assert_eq!(
        attack(&mut game, "source", "P2.leader"),
        "cannot-attack",
        "the live opposing follower count controls the leader prohibition"
    );
    resolved(
        game.activate_internal_card("producer", AbilityId(1), PlayerId { seat: 1 })
            .unwrap(),
    );
    game.resume_internal_card().unwrap();
    assert_eq!(
        attack(&mut game, "source", "P2.leader"),
        "resolved",
        "the live opposing follower count controls the leader prohibition"
    );
}

#[test]
fn installed_attack_permissions_reject_disconnected_turn_intervals() {
    let mut game = Game::from_selected_effects(
        producer_selection().clone(),
        &draw_position(),
        &Value::Null,
        &Value::Null,
        "attack-rejection",
    )
    .unwrap();
    let affected = Binding::new(1, ScopeId(2));
    let captured = Selector::Bound {
        reference: affected,
    };
    let duration = Duration {
        end: DurationEnd::NoTemporalExpiry {},
        anchor: TimeAnchor::Installation {},
        usage: None,
        intervals: vec![Interval::DuringNextTurn {
            player: PlayerRef::Controller {},
        }],
    };
    let action = Action::InstallEffect {
        subjects: InstallationSubjects::Objects {
            objects: Selector::Objects {
                objects: vec![ObjectOperand::SourceHolder {}],
            },
            affected,
        },
        capture: InstallationTime::InstructionStart,
        effect: Box::new(Effect::Permission {
            subject: PermissionSubject::Objects {
                objects: captured.clone(),
            },
            action: ActionPattern::Attack {
                attacker: captured,
                target: None,
            },
            polarity: Polarity::Forbid,
            condition: Expr::Literal(Bool(true)),
            duration: duration.clone(),
            rule: RuleId(133),
        }),
        duration,
    };
    assert!(
        matches!(
            game.load_internal_card("producer", &producer(action)),
            Err(EngineFailure::Unsupported(_))
        ),
        "an indefinite attack restriction cannot carry a next-turn interval"
    );
}
