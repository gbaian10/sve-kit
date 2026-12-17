//! A live printed rule changes combat damage without changing power or ability damage.
use super::{
    Ability, AbilityOrigin, AbilitySource, Bool, Duration, Effect, Expr, ObjectOperand, PlayerRef,
    RuleModifier, ScopeId, Selector, ZoneKind,
};

pub(crate) fn ability(
    source: AbilitySource,
    scope: ScopeId,
    objects: Selector,
    condition: Expr<Bool>,
) -> Ability {
    Ability::declaring(
        scope,
        source.clone(),
        vec![ZoneKind::Field],
        vec![Effect::RuleModifier {
            modifier: RuleModifier::BattleDamageBasis { objects },
            condition,
            duration: Duration::permanent(),
            source,
        }],
    )
}

pub(crate) fn projection(candidate: &Ability) -> Option<(&Selector, &Expr<Bool>)> {
    let [
        Effect::RuleModifier {
            modifier: RuleModifier::BattleDamageBasis { objects },
            condition,
            ..
        },
    ] = candidate.declarations.as_slice()
    else {
        return None;
    };
    if !matches!(candidate.source.origin, AbilityOrigin::Printed { .. })
        || candidate.source.holder != (ObjectOperand::SourceHolder {})
        || candidate.source.controller != (PlayerRef::Controller {})
    {
        return None;
    }
    let mut expected = ability(
        candidate.source.clone(),
        candidate.scope,
        objects.clone(),
        condition.clone(),
    );
    expected.id = candidate.id;
    (*candidate == expected).then_some((objects, condition))
}
