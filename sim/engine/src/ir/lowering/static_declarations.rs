use super::{
    Ability, Allocator, BodyContext, CardCoordinates, Located, LoweringError, ScopeId, SourceSpan,
    ability_source, ast, entry_posture, move_replacement, other_costs, prevention, source_span,
    static_keywords, target_priority, trigger_multiplicity, unsupported,
};
use crate::ir::{AbilitySource, Effect, ZoneKind};
use core::mem::swap;
use core::slice::from_ref;

type Lower = fn(
    &mut Allocator,
    &str,
    &ast::Ability,
    ScopeId,
    SourceSpan,
    &[ast::StaticEffect],
    &mut Allocator,
) -> Result<Located<Ability>, LoweringError>;

fn provider(effect: &ast::StaticEffect) -> Option<Lower> {
    if static_keywords::grant(effect).is_some() {
        return Some(static_keywords::lower_at_source);
    }
    match effect {
        ast::StaticEffect::MakeType(_) => Some(super::kind_change::lower_at_source),
        ast::StaticEffect::MustTarget(_) => Some(target_priority::lower_at_source),
        ast::StaticEffect::EntersActed(_) => Some(entry_posture::lower_at_source),
        ast::StaticEffect::BanishInstead(_) => Some(move_replacement::lower_at_source),
        ast::StaticEffect::ExtraTrigger(_) => Some(trigger_multiplicity::lower_at_source),
        ast::StaticEffect::Prevent(_)
        | ast::StaticEffect::DamageMod(_)
        | ast::StaticEffect::DamageCap(_)
        | ast::StaticEffect::TakeLeaderDamage(_)
        | ast::StaticEffect::If(_) => Some(prevention::lower_at_source),
        ast::StaticEffect::CostMod(_) | ast::StaticEffect::EvolveCostMod(_) => {
            Some(other_costs::lower_at_source)
        }
        ast::StaticEffect::UnlimitedEvolve(_)
        | ast::StaticEffect::ChoiceAny(_)
        | ast::StaticEffect::RuleOverride(_)
        | ast::StaticEffect::Reroll(_)
        | ast::StaticEffect::AlsoNamed(_)
        | ast::StaticEffect::Grant(_)
        | ast::StaticEffect::Cannot(_)
        | ast::StaticEffect::NoTrigger(_)
        | ast::StaticEffect::IgnoreWard(_)
        | ast::StaticEffect::MustAttack(_) => None,
    }
}

/// A static ability whose declarations are lowered in a body-free context sharing `bindings`.
pub(super) fn declaring(
    allocator: &mut Allocator,
    entry: &ast::Ability,
    scope: ScopeId,
    source: SourceSpan,
    bindings: &mut Allocator,
    active_zones: Vec<ZoneKind>,
    declare: impl FnOnce(&mut BodyContext<'_>, &AbilitySource) -> Result<Vec<Effect>, LoweringError>,
) -> Result<Located<Ability>, LoweringError> {
    let origin = ability_source(&source, None);
    let empty = ast::Body::default();
    let mut context = BodyContext::new(entry, scope, &empty, None, allocator);
    swap(&mut context.allocator, bindings);
    let declarations = declare(&mut context, &origin)?;
    swap(&mut context.allocator, bindings);
    Ok(Located {
        source,
        node: Ability::declaring(scope, origin, active_zones, declarations),
    })
}

pub(super) fn supports(head: &ast::Static) -> bool {
    !head.effects.is_empty() && head.effects.iter().all(|effect| provider(effect).is_some())
}

pub(super) fn lower(
    allocator: &mut Allocator,
    key: &CardCoordinates<'_>,
    path: &str,
    entry: &ast::Ability,
    scope: ScopeId,
) -> Result<Located<Ability>, LoweringError> {
    let head = entry.r#static.as_ref().ok_or_else(|| unsupported(path))?;
    let source = source_span(key, path, entry)?;
    let mut output: Option<Located<Ability>> = None;
    // Candidate bindings belong to the whole ability, even across provider contexts.
    let mut bindings = Allocator::default();
    for effect in &head.effects {
        let lower = provider(effect).ok_or_else(|| unsupported(path))?;
        let mut next = lower(
            allocator,
            path,
            entry,
            scope,
            source.clone(),
            from_ref(effect),
            &mut bindings,
        )?;
        if let Some(output) = &mut output {
            if next.node.active_zones != output.node.active_zones {
                return Err(unsupported(path));
            }
            output.node.declarations.append(&mut next.node.declarations);
        } else {
            output = Some(next);
        }
    }
    output.ok_or_else(|| unsupported(path))
}
