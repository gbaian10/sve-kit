//! Printed EX permissions may replace a nonzero Choice count with any number of modes.
use super::{
    Ability, AbilityOrigin, AbilitySource, ActionPattern, Bool, Cardinality, Duration, Effect,
    Expr, Nat, ObjectOperand, PermissionSubject, PlayerRef, PlayerRelation, PlayerSet, Polarity,
    RuleId, ScopeId, TextQuantifier, ZoneKind,
};

pub(crate) fn ability(source: AbilitySource, scope: ScopeId) -> Ability {
    Ability::declaring(
        scope,
        source,
        vec![ZoneKind::Ex],
        vec![Effect::Permission {
            subject: PermissionSubject::Players {
                players: PlayerSet {
                    relation: PlayerRelation::SelfPlayer,
                    relative_to: PlayerRef::Controller {},
                    cardinality: Cardinality {
                        minimum: Nat(1),
                        maximum: Some(Nat(1)),
                    },
                    text_quantifier: TextQuantifier::Implicit,
                },
            },
            action: ActionPattern::ChooseMode {
                cardinality: Cardinality {
                    minimum: Nat(0),
                    maximum: None,
                },
            },
            polarity: Polarity::Allow,
            condition: Expr::Literal(Bool(true)),
            duration: Duration::permanent(),
            rule: RuleId(133),
        }],
    )
}

pub(crate) fn is_static(candidate: &Ability) -> bool {
    if !matches!(candidate.source.origin, AbilityOrigin::Printed { .. })
        || candidate.source.holder != (ObjectOperand::SourceHolder {})
        || candidate.source.controller != (PlayerRef::Controller {})
    {
        return false;
    }
    let mut expected = ability(candidate.source.clone(), candidate.scope);
    expected.id = candidate.id;
    *candidate == expected
}
