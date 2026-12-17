//! A live printed provider supplies the population counted by `SpellChain`.
use super::{
    Ability, AbilityOrigin, AbilitySource, Bool, Duration, Effect, Expr, ObjectOperand, PlayerRef,
    RuleModifier, ScopeId, Selector, ZoneKind,
};

pub(crate) fn ability(
    source: AbilitySource,
    scope: ScopeId,
    player: PlayerRef,
    population: Selector,
    condition: Expr<Bool>,
) -> Ability {
    Ability::declaring(
        scope,
        source.clone(),
        vec![ZoneKind::Field],
        vec![Effect::RuleModifier {
            modifier: RuleModifier::SpellChainPopulation { player, population },
            condition,
            duration: Duration::permanent(),
            source,
        }],
    )
}

pub(crate) fn projection(candidate: &Ability) -> Option<(&PlayerRef, &Selector, &Expr<Bool>)> {
    let [
        Effect::RuleModifier {
            modifier: RuleModifier::SpellChainPopulation { player, population },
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
        player.clone(),
        population.clone(),
        condition.clone(),
    );
    expected.id = candidate.id;
    (*candidate == expected).then_some((player, population, condition))
}
