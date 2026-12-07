use super::{Context, Continuation, Execution, Game, Generation, Result, seat_name, unsupported};
use crate::game::internal::admission::PlannedAbility;
use crate::game::internal::card::play::ability_cost;
use crate::game::internal::grant::EffectiveAbility;
use crate::game::internal::observation::EffectOrigin;
use crate::game::internal::player::CandidateLinks;
use crate::game::internal::source::SourceInformation;
use crate::game::internal::{AbilityOption, InputDomain, InstructionOutcome, Slot, Wait};
use crate::game::player::AbilityChoice;
use crate::game::player::Viewer;
use crate::invalid;
use crate::ir::ability_play;
use crate::ir::{
    Ability, AbilityChoiceKind, AbilityCostPolicy, AbilityKind, AbilityOrigin,
    AbilityQualification, Action, Binding, Decision, Instruction, KeywordId, ObjectRef,
    RuntimeAbilityReference, RuntimeAbilitySource, TurnId,
};

#[derive(Clone, Debug)]
pub(in crate::game::internal) struct AbilityWait {
    links: CandidateLinks,
    binding: Binding<RuntimeAbilityReference>,
    filter: AbilityChoiceKind,
    candidates: Vec<RuntimeAbilitySource>,
    origins: Vec<EffectOrigin>,
}

impl AbilityWait {
    pub(in crate::game::internal) fn player_choices(
        &self,
        game: &Game,
        actor: Viewer,
        options: &[AbilityOption],
    ) -> Result<Vec<AbilityChoice>> {
        if options.len() != self.candidates.len() || options.len() != self.origins.len() {
            return Err(invalid("inconsistent ability choices"));
        }
        options
            .iter()
            .zip(&self.candidates)
            .zip(&self.origins)
            .map(|((option, source), origin)| {
                Ok(AbilityChoice {
                    handle: option.handle,
                    source_card: option.source_card.clone(),
                    source_line: option.source_line,
                    source_section: option.source_section.clone(),
                    holder: self.links.observed(game, actor, Some(source.holder))?,
                    source: origin.observed(game, actor),
                })
            })
            .collect()
    }

    pub(in crate::game::internal) fn validate(
        &self,
        game: &mut Game,
        execution: &Execution,
        handle: u64,
    ) -> Result<RuntimeAbilitySource> {
        let source = *self
            .candidates
            .get(usize::try_from(handle).map_err(invalid)?)
            .ok_or_else(|| invalid("foreign ability handle"))?;
        if game
            .current_ability(execution, source, self.filter)?
            .is_none()
        {
            return Err(invalid("ability choice is no longer effective"));
        }
        Ok(source)
    }

    pub(in crate::game::internal) fn bind(
        &self,
        execution: &mut Execution,
        source: Option<RuntimeAbilitySource>,
    ) {
        execution.slots.insert(
            self.binding.key(),
            Slot::Ability {
                source,
                filter: self.filter,
            },
        );
    }
}

pub(in crate::game::internal) fn check_action(action: &Action) -> Result<()> {
    if matches!(action, Action::PlayAbility { .. }) && ability_play::selection(action).is_none() {
        return Err(unsupported("effect ability play shape"));
    }
    Ok(())
}

pub(in crate::game::internal) fn check_choice(decision: &Decision) -> Result<()> {
    ability_play::choice(decision)
        .map(|_| ())
        .ok_or_else(|| unsupported("effective ability choice shape"))
}

fn matches(ability: &Ability, filter: AbilityChoiceKind) -> bool {
    match filter {
        AbilityChoiceKind::EvolutionTime | AbilityChoiceKind::CopiedEvolutionTime => {
            ability.kind == AbilityKind::Triggered
                && matches!(
                    ability.source.origin,
                    AbilityOrigin::Keyword {
                        keyword: KeywordId::OnEvolve,
                        ..
                    }
                )
        }
        AbilityChoiceKind::UnionBurst => {
            ability.qualification == AbilityQualification::UnionBurst
                && matches!(
                    ability.kind,
                    AbilityKind::Triggered | AbilityKind::Activated
                )
        }
    }
}

impl Game {
    fn effective_ability_candidates(
        &mut self,
        execution: &Execution,
        holder: ObjectRef,
        filter: AbilityChoiceKind,
    ) -> Result<Vec<(RuntimeAbilitySource, EffectiveAbility)>> {
        let Some(physical) = execution.ids.get(holder.id) else {
            return Ok(vec![]);
        };
        let Some(object) = self.state.objects.get(physical) else {
            return Ok(vec![]);
        };
        if object.generation != holder.generation.0
            || object.zone != "field"
            || object.controller != seat_name(execution.context.controller)?
        {
            return Ok(vec![]);
        }
        if filter == AbilityChoiceKind::UnionBurst && !self.internal_ub_enabled(physical)? {
            return Ok(vec![]);
        }
        let mut candidates = vec![];
        if filter == AbilityChoiceKind::CopiedEvolutionTime
            && execution.copied_holder != Some(holder)
        {
            return Ok(candidates);
        }
        for ability in &self.internal_effective_abilities(physical)? {
            if !matches(&ability.node, filter)
                || (filter == AbilityChoiceKind::CopiedEvolutionTime && ability.grant.is_some())
                || self.internal_ability_forbidden(physical, &ability.node)?
            {
                continue;
            }
            let source = self.internal_effective_source(physical, ability)?;
            if matches!(
                filter,
                AbilityChoiceKind::EvolutionTime | AbilityChoiceKind::CopiedEvolutionTime
            ) && let Some(limit) = ability.node.play.as_ref().and_then(|play| play.limit)
                && !self.card_runtime.quota_available(
                    source.instance,
                    TurnId(self.state.schedule.current()?),
                    limit,
                )
            {
                continue;
            }
            candidates.push((source, ability.clone()));
        }
        Ok(candidates)
    }

    fn current_ability(
        &mut self,
        execution: &Execution,
        source: RuntimeAbilitySource,
        filter: AbilityChoiceKind,
    ) -> Result<Option<EffectiveAbility>> {
        Ok(self
            .effective_ability_candidates(execution, source.holder, filter)?
            .into_iter()
            .find_map(|(current, definition)| (current == source).then_some(definition)))
    }

    pub(in crate::game::internal) fn internal_ability_choice(
        &mut self,
        execution: &mut Execution,
        decision: &Decision,
    ) -> Result<()> {
        let (holder, filter, binding) = ability_play::choice(decision)
            .ok_or_else(|| unsupported("effective ability choice"))?;
        let reference = execution.object(self, holder)?;
        let candidates = self.effective_ability_candidates(execution, reference, filter)?;
        let options = candidates
            .iter()
            .enumerate()
            .map(|(index, (_, ability))| {
                let source = &ability.definition.source;
                Ok(AbilityOption {
                    handle: u64::try_from(index).map_err(invalid)?,
                    source_card: source.card_no.clone(),
                    source_line: source.line,
                    source_section: source.section.clone(),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let origins = candidates
            .iter()
            .map(|(source, _)| {
                SourceInformation::current(self, *source)
                    .map(|information| information.origin().clone())
            })
            .collect::<Result<Vec<_>>>()?;
        let wait = AbilityWait {
            origins,
            links: CandidateLinks::capture(
                self,
                execution,
                candidates.iter().map(|(source, _)| source.holder),
            )?,
            binding,
            filter,
            candidates: candidates.into_iter().map(|(source, _)| source).collect(),
        };
        if wait.candidates.is_empty() {
            wait.bind(execution, None);
            return Ok(());
        }
        self.internal_wait(
            execution,
            decision.id,
            execution.context.controller,
            InputDomain::Abilities(options),
            Wait::Ability(wait),
        )
    }

    pub(in crate::game::internal) fn internal_nested_ability(
        &mut self,
        execution: &mut Execution,
        instruction: &Instruction,
    ) -> Result<()> {
        let (binding, policy) = ability_play::selection(&instruction.action)
            .ok_or_else(|| unsupported("effect ability play"))?;
        let Some(Slot::Ability { source, filter }) = execution.slots.get(&binding.key()) else {
            return Err(invalid("missing effective ability choice"));
        };
        let filter = *filter;
        if !ability_play::compatible_cost(filter, policy) {
            return Err(unsupported("ability choice cost policy"));
        }
        let Some(source) = *source else {
            execution
                .receipts
                .insert(instruction.receipt, InstructionOutcome::NestedPlay(None));
            return Ok(());
        };
        let Some(ability) = self.current_ability(execution, source, filter)? else {
            execution
                .receipts
                .insert(instruction.receipt, InstructionOutcome::NestedPlay(None));
            return Ok(());
        };
        let holder = execution
            .ids
            .get(source.holder.id)
            .ok_or_else(|| invalid("missing selected ability holder"))?
            .to_owned();
        self.nested_attempt(
            execution,
            instruction.receipt,
            None,
            |game, continuation| {
                game.prepare_effect_ability(
                    &holder,
                    source,
                    ability.definition.clone(),
                    policy,
                    continuation,
                )
            },
        )
    }

    fn prepare_effect_ability(
        &mut self,
        holder: &str,
        source: RuntimeAbilitySource,
        ability: PlannedAbility,
        policy: AbilityCostPolicy,
        continuation: Box<Continuation>,
    ) -> Result<Execution> {
        self.check_internal_resources()?;
        let mut execution = self.fresh_card_execution(
            Context {
                source: holder.into(),
                generation: Generation(source.holder.generation.0),
                controller: source.controller,
            },
            Some(&ability),
        )?;
        execution.nested = Some(continuation);
        execution.bind_source(self, source)?;
        if let Some(play) = &ability.node.play {
            if policy == AbilityCostPolicy::WaiveOriginal {
                ability_cost::seed_original_x(&mut execution, &play.parameters)?;
            }
            self.internal_use_prerequisite(&execution, &play.costs)?;
            execution.captures(self, &play.captures)?;
        }
        self.prepare_ability_play(&mut execution, ability, policy)?;
        Ok(execution)
    }
}
