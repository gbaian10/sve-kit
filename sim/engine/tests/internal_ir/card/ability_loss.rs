use super::*;

fn input() -> Value {
    let mut input = boxed::tree();
    input["cards"]["unit-follower"]["abilities"][1]["activate"]["do"] = json!([
        {"apply":{"on":"enemy","effect":{"lose_abilities":{}}}}
    ]);
    input
}

fn loss_mut(card: &mut CardProgram) -> &mut Action {
    let ability = card
        .abilities
        .iter_mut()
        .find(|ability| ability.source.line == 2)
        .unwrap();
    let Node::Instruction { instruction } = &mut ability.node.body.as_mut().unwrap().steps[0].node
    else {
        panic!("ability removal instruction")
    };
    &mut instruction.action
}

#[test]
fn ability_loss_rejects_unneeded_author_shapes_and_raw_scopes_or_expiry() {
    for body in [
        json!({"apply":{"on":"enemy","effect":{"lose_abilities":{}},"until":{"during_next_turn":{"who":"opp"}}}}),
        json!({"apply":{"on":{"who":"opp","zone":"field","kind":"follower"},"effect":{"lose_abilities":{}}}}),
        json!({"apply":{"on":"enemy","effect":{"lose_abilities":{"on":"enemy"}}}}),
    ] {
        let mut input = input();
        input["cards"]["unit-follower"]["abilities"][1]["activate"]["do"] = json!([body]);
        lowerer().lower(&input).unwrap_err();
    }
    let (_, program) = boxed::board_with(&input(), false);
    for variant in 0_u8..11 {
        let mut raw = program.card().clone();
        let Action::RemoveAbility {
            scope,
            duration,
            subjects,
            timestamp,
        } = loss_mut(&mut raw)
        else {
            panic!("raw removal")
        };
        match variant {
            0 => {
                *scope = RemoveScope::Matching {
                    predicate: Box::new(AbilityPredicate {
                        kind: None,
                        keyword: Some(KeywordId::Ward),
                        except: vec![],
                        holder: None,
                        origin: None,
                    }),
                }
            }
            1 => duration.end = DurationEnd::EndResolution {},
            2 => *subjects = zone(ZoneKind::Field, 99),
            3 => {
                duration.end = DurationEnd::SourceZoneExit {
                    source: ObjectOperand::SourceHolder {},
                    zone: ZoneKind::Field,
                }
            }
            4 => {
                duration.end = DurationEnd::CurrentTurnEnd {};
                duration.intervals = vec![Interval::DuringNextTurn {
                    player: PlayerRef::ProposedDamageRecipient {},
                }];
            }
            5 => *subjects = Selector::Objects { objects: vec![] },
            6 => {
                *subjects = Selector::Objects {
                    objects: vec![ObjectOperand::SourceHolder {}; 2],
                }
            }
            7 => {
                duration.end = DurationEnd::NextTurnEnd {
                    player: PlayerRef::ProposedDamageRecipient {},
                }
            }
            8 => {
                *timestamp = TimestampBasis::ZoneEntry {
                    object: ObjectOperand::SourceHolder {},
                }
            }
            9 => {
                duration.anchor = TimeAnchor::Bound {
                    binding: Binding::new(999, ScopeId(1)),
                }
            }
            10 => {
                duration.usage = Some(UseLimit {
                    count: Nat(1),
                    scope: UsageScope::PerObject {
                        object: ObjectOperand::SourceHolder {},
                    },
                });
            }
            _ => panic!("unknown removal fixture variant"),
        }
        WellFormedCardProgram::check(raw).unwrap_err();
    }
}

#[path = "ability_loss/lifetimes.rs"]
mod lifetimes;
