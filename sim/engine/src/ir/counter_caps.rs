//! Printed counter caps constrain additions while their field ability is effective.
use super::{
    Ability, AbilityOrigin, AbilitySource, Bool, CounterKind, Duration, Effect, Expr, Holder, Nat,
    ObjectOperand, PlayerRef, RuleModifier, ScopeId, ZoneKind,
};

pub(crate) fn ability(
    source: AbilitySource,
    scope: ScopeId,
    kind: CounterKind,
    cap: Nat,
) -> Ability {
    Ability::declaring(
        scope,
        source.clone(),
        vec![ZoneKind::Field],
        vec![Effect::RuleModifier {
            modifier: RuleModifier::CounterCap {
                holder: Holder::Object {
                    object: ObjectOperand::SourceHolder {},
                },
                kind,
                cap,
            },
            condition: Expr::Literal(Bool(true)),
            duration: Duration::permanent(),
            source,
        }],
    )
}

pub(crate) fn projection(candidate: &Ability) -> Option<(&CounterKind, Nat)> {
    let [
        Effect::RuleModifier {
            modifier: RuleModifier::CounterCap { kind, cap, .. },
            ..
        },
    ] = candidate.declarations.as_slice()
    else {
        return None;
    };
    if kind.0.is_empty()
        || i64::try_from(cap.0).is_err()
        || !matches!(candidate.source.origin, AbilityOrigin::Printed { .. })
        || candidate.source.holder != (ObjectOperand::SourceHolder {})
        || candidate.source.controller != (PlayerRef::Controller {})
    {
        return None;
    }
    let mut expected = ability(
        candidate.source.clone(),
        candidate.scope,
        kind.clone(),
        *cap,
    );
    expected.id = candidate.id;
    (*candidate == expected).then_some((kind, *cap))
}
