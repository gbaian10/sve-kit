use super::*;

pub(super) fn source_read(
    object: &ObjectView,
    view: CharacteristicView,
    property: Option<Stat>,
) -> Expr<Int> {
    Expr::Compute(Box::new(IntOperation::InformationOrZero {
        information: property.map_or_else(
            || NumberRead::Cost {
                object: object.clone(),
                view,
            },
            |property| NumberRead::Stats {
                object: object.clone(),
                view,
                property,
            },
        ),
    }))
}

pub(super) fn source_hit(id: u64, amount: Expr<Int>) -> Located<Node> {
    instruction(
        id,
        Action::Damage {
            recipients: RecipientSet::Leaders {
                players: players(PlayerRelation::Opponents),
            },
            amount: DamageAmount::Uniform { amount },
            flags: DamageFlags::Ability,
            source: ObjectView::SourceInformation {},
            batch: BatchPolicy::Instruction {},
        },
    )
}

fn departed_body(read_view: &ObjectView) -> Vec<Located<Node>> {
    let information = ObjectView::SourceInformation {};
    vec![
        source_hit(
            1,
            source_read(
                &information,
                CharacteristicView::Original,
                Some(Stat::Attack),
            ),
        ),
        numeric::buff(2, 2, 1),
        movement::put(
            3,
            Selector::Objects {
                objects: vec![ObjectOperand::SourceHolder {}],
            },
            OwnerZone::Cemetery,
        ),
        source_hit(
            4,
            source_read(read_view, CharacteristicView::Effective, Some(Stat::Attack)),
        ),
        source_hit(
            5,
            source_read(&information, CharacteristicView::Original, Some(Stat::Life)),
        ),
        source_hit(
            6,
            source_read(&information, CharacteristicView::Effective, None),
        ),
    ]
}

#[test]
fn source_information_requires_whole_ability_proof_and_rejects_forged_lki() {
    let information = ObjectView::SourceInformation {};
    let body = departed_body(&information);
    WellFormedProgram::check(super::super::body(1, body.clone())).unwrap_err();
    let a = ability(1, body);
    let mut forged = a.clone();
    if let Node::Instruction { instruction } = &mut forged.node.body.as_mut().unwrap().steps[3].node
        && let Action::Damage { source, .. } = &mut instruction.action
    {
        *source = ObjectView::LastKnown {
            object: Box::new(ObjectOperand::SourceHolder {}),
            reason: LkiReason::SourceDeparted,
        };
    }
    WellFormedCardProgram::check(CardProgram {
        card_play_costs: vec![],
        abilities: vec![forged],
    })
    .unwrap_err();
    let role = |object: ObjectView| {
        let mut role = a.clone();
        role.node.body.as_mut().unwrap().steps = vec![node(Node::Capture {
            capture: Capture::Player {
                at: CaptureTime::AtResolution { scope: ScopeId(1) },
                value: Expr::Live(Box::new(PlayerRead::Role {
                    object,
                    role: Role::Controller,
                })),
                into: CaptureRef {
                    binding: Binding::new(1, ScopeId(1)),
                },
            },
        })];
        WellFormedCardProgram::check(CardProgram {
            card_play_costs: vec![],
            abilities: vec![role],
        })
    };
    role(ObjectView::Current {
        object: Box::new(ObjectOperand::SourceHolder {}),
    })
    .unwrap();
    role(information.clone()).unwrap_err();

    // Play-time captures run before the Spell reaches Resolution, so they get no source producer.
    let at_play = |value: Expr<Int>| {
        let mut spell = play::spell(vec![source_hit(1, Expr::Literal(Int(1)))]);
        spell
            .node
            .play
            .as_mut()
            .unwrap()
            .captures
            .push(Capture::Integer {
                at: CaptureTime::AtPlay {
                    execution: ExecutionRef::Current {},
                },
                value,
                into: CaptureRef {
                    binding: Binding::new(80, ScopeId(1)),
                },
            });
        let mut game = game(1, 0);
        let before = exact_authority(&game);
        let loaded = game.load_internal_card("unit-spell", &card(vec![spell]));
        if loaded.is_err() {
            assert_eq!(exact_authority(&game), before);
        }
        loaded
    };
    at_play(Expr::Literal(Int(1))).unwrap();
    let error = at_play(source_read(
        &information,
        CharacteristicView::Original,
        None,
    ))
    .unwrap_err();
    assert!(
        matches!(&error, sve_engine::EngineFailure::Unsupported(message)
        if message.contains("play-time source information"))
    );
}
