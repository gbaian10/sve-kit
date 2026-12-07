//! A simultaneous admission commits quota and occurrences only after every controller chooses.
use super::{
    Game, PendingOccurrence, PendingOption, PlayerId, Result, invalid, player_id, unsupported,
};
use crate::game::internal::{Execution, InputDomain, Wait};
use crate::game::player::EarlierQuotaChoice;
use crate::game::player::QuotaQuestion;
use crate::game::player::Viewer;
use crate::game::player::observation::{PendingTrigger, viewer};
use crate::ir::{
    AbilityCostPolicy, AbilityInstanceId, BatchPolicy, DecisionId, LimitSpec, TriggerAggregation,
};
use alloc::collections::{BTreeMap, BTreeSet, VecDeque};

/// One earlier controller's public choice in the same simultaneous admission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuotaSelection {
    /// Controller who made this selection.
    pub actor: PlayerId,
    /// Public occurrence context; its handle is no longer answerable.
    pub occurrence: PendingOption,
}

/// Only this question's choices and the simultaneous batch's prior public choices.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuotaDomain {
    /// Token-scoped handles, never event objects or authority identities.
    pub candidates: Vec<PendingOption>,
    /// Completed earlier choices visible under the turn-player-first rule.
    pub earlier: Vec<QuotaSelection>,
}

#[derive(Clone, Debug, Default)]
pub(in crate::game::internal) struct Admission {
    ready: Vec<PendingOccurrence>,
    groups: VecDeque<QuotaGroup>,
    earlier: Vec<EarlierSelection>,
}

#[derive(Clone, Debug)]
struct EarlierSelection {
    selection: QuotaSelection,
    pending: u64,
}

#[derive(Clone, Debug)]
struct QuotaGroup {
    candidates: Vec<PendingOccurrence>,
    remaining: u64,
}

impl Game {
    pub(in crate::game) fn observed_admission_group(&self, perspective: Viewer) -> Result<bool> {
        let Some(group) = self
            .card_runtime
            .control
            .admission
            .as_ref()
            .and_then(|plan| plan.groups.front())
        else {
            return Ok(false);
        };
        // An unrelated public pending must not disclose a hidden quota group.
        for pending in &group.candidates {
            if let Some(observed) = pending.observed(self, perspective, Some(group.remaining)) {
                observed?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(in crate::game::internal) fn player_quota_question(
        &self,
        actor: Viewer,
        domain: &QuotaDomain,
    ) -> Result<QuotaQuestion> {
        let plan = self
            .card_runtime
            .control
            .admission
            .as_ref()
            .ok_or_else(|| invalid("missing frozen quota admission"))?;
        let group = plan
            .groups
            .front()
            .ok_or_else(|| invalid("missing frozen quota group"))?;
        if group.candidates.len() != domain.candidates.len()
            || plan.earlier.len() != domain.earlier.len()
        {
            return Err(invalid("inconsistent quota coordinates"));
        }
        let candidates = domain
            .candidates
            .iter()
            .zip(&group.candidates)
            .map(|(option, pending)| pending.player_option(self, actor, option))
            .collect();
        let earlier = domain
            .earlier
            .iter()
            .zip(&plan.earlier)
            .map(|(selection, frozen)| {
                if selection != &frozen.selection {
                    return Err(invalid("inconsistent earlier quota coordinates"));
                }
                let pending = plan
                    .ready
                    .iter()
                    .find(|pending| pending.id == frozen.pending)
                    .ok_or_else(|| invalid("missing frozen earlier quota occurrence"))?;
                Ok(EarlierQuotaChoice {
                    actor: viewer(super::super::seat_name(selection.actor)?)?,
                    occurrence: pending.player_option(self, actor, &selection.occurrence),
                })
            })
            .collect::<Result<_>>()?;
        Ok(QuotaQuestion {
            candidates,
            earlier,
        })
    }

    pub(super) fn internal_admit_pending(
        &mut self,
        candidates: Vec<PendingOccurrence>,
    ) -> Result<()> {
        if self.card_runtime.control.admission.is_some() {
            return Err(invalid("another trigger admission is still pending"));
        }
        let mut plan = Admission::default();
        let mut limited: BTreeMap<AbilityInstanceId, (LimitSpec, Vec<PendingOccurrence>)> =
            BTreeMap::new();
        let mut batches = BTreeSet::new();
        let mut event_patterns = BTreeMap::new();
        for candidate in candidates {
            if let Some(trigger) = &candidate.ability.node.trigger {
                let key = (candidate.source.instance, candidate.header.id);
                if event_patterns
                    .get(&key)
                    .is_some_and(|pattern| pattern != &trigger.on)
                {
                    continue;
                }
                event_patterns.insert(key, trigger.on.clone());
            }
            if let Some(trigger) = &candidate.ability.node.trigger {
                match trigger.aggregation {
                    TriggerAggregation::PerFact {} => {}
                    TriggerAggregation::PerBatch {
                        key: BatchPolicy::Instruction {},
                    } => {
                        let batch = candidate
                            .header
                            .batch
                            .ok_or_else(|| invalid("missing instruction batch"))?;
                        if !batches.insert((candidate.source.instance, batch)) {
                            continue;
                        }
                    }
                    TriggerAggregation::PerBatch {
                        key: BatchPolicy::Simultaneous { .. },
                    } => {
                        return Err(unsupported("simultaneous trigger aggregation"));
                    }
                }
            }
            let limit = candidate
                .ability
                .node
                .trigger
                .as_ref()
                .and_then(|trigger| trigger.limit);
            if let Some(limit) = limit {
                if self.card_runtime.quota_available(
                    candidate.source.instance,
                    candidate.header.time.turn,
                    limit,
                ) {
                    limited
                        .entry(candidate.source.instance)
                        .or_insert_with(|| (limit, Vec::new()))
                        .1
                        .push(candidate);
                }
            } else {
                plan.ready.push(candidate);
            }
        }
        for (limit, group) in limited.into_values() {
            // One producer supplies a simultaneous batch, so every candidate shares a turn.
            let first = group
                .first()
                .ok_or_else(|| invalid("empty limited trigger group"))?;
            let remaining = self.card_runtime.quota_remaining(
                first.source.instance,
                first.header.time.turn,
                limit,
            );
            if u64::try_from(group.len()).map_err(invalid)? <= remaining {
                plan.ready.extend(group);
            } else {
                plan.groups.push_back(QuotaGroup {
                    candidates: group,
                    remaining,
                });
            }
        }
        let active = player_id(self.active())?;
        plan.groups.make_contiguous().sort_by_key(|group| {
            group
                .candidates
                .first()
                .is_some_and(|p| p.source.controller != active)
        });
        self.internal_commit_admission(plan)
    }

    fn internal_commit_admission(&mut self, plan: Admission) -> Result<()> {
        if !plan.groups.is_empty() {
            self.card_runtime.control_mut().admission = Some(plan);
            return Ok(());
        }
        for pending in plan.ready {
            if let Some(limit) = pending
                .ability
                .node
                .trigger
                .as_ref()
                .and_then(|trigger| trigger.limit)
            {
                self.card_runtime.consume_quota(
                    pending.source.instance,
                    pending.header.time.turn,
                    limit,
                    AbilityCostPolicy::Normal,
                )?;
            }
            #[cfg(feature = "runner")]
            if let Some(cause) = &pending.entry_cause
                && let Ok((_, line)) = super::printed_origin(&pending.ability.node.source.origin)
            {
                self.referee_trace_pending(pending.id, &pending.holder, line.0, cause);
            }
            if self.player_events.active() {
                let views =
                    [Viewer::P1, Viewer::P2].map(|viewer| Ok(pending.event(self, viewer, None)));
                self.record_player_pending_views(views);
            }
            self.card_runtime.control_mut().pending.push(pending);
        }
        Ok(())
    }

    pub(super) fn internal_quota_domain(&self) -> Result<Option<(PlayerId, QuotaDomain)>> {
        let Some(plan) = &self.card_runtime.control.admission else {
            return Ok(None);
        };
        let group = plan
            .groups
            .front()
            .ok_or_else(|| invalid("missing quota group"))?;
        let actor = group
            .candidates
            .first()
            .ok_or_else(|| invalid("empty quota group"))?
            .source
            .controller;
        let candidates = group
            .candidates
            .iter()
            .enumerate()
            .map(|(index, pending)| {
                pending.public_option(
                    u64::try_from(index)
                        .map_err(invalid)?
                        .checked_add(1)
                        .ok_or_else(|| invalid("quota handles exhausted"))?,
                )
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Some((
            actor,
            QuotaDomain {
                candidates,
                earlier: plan
                    .earlier
                    .iter()
                    .map(|earlier| earlier.selection.clone())
                    .collect(),
            },
        )))
    }

    pub(in crate::game::internal) fn internal_quota_wait(
        &mut self,
        execution: &mut Execution,
    ) -> Result<bool> {
        let Some((actor, domain)) = self.internal_quota_domain()? else {
            return Ok(false);
        };
        let count = domain.candidates.len();
        self.internal_wait(
            execution,
            DecisionId(0),
            actor,
            InputDomain::TriggerQuota(domain),
            Wait::TriggerQuota { count },
        )?;
        Ok(true)
    }

    pub(in crate::game::internal) fn internal_quota_answer(&mut self, handle: u64) -> Result<()> {
        let mut plan = self
            .card_runtime
            .control_mut()
            .admission
            .take()
            .ok_or_else(|| invalid("missing quota admission"))?;
        let mut group = plan
            .groups
            .pop_front()
            .ok_or_else(|| invalid("missing quota candidates"))?;
        let index = usize::try_from(
            handle
                .checked_sub(1)
                .ok_or_else(|| invalid("unknown quota handle"))?,
        )
        .map_err(invalid)?;
        if index >= group.candidates.len() {
            return Err(invalid("unknown quota handle"));
        }
        let chosen = group.candidates.remove(index);
        plan.earlier.push(EarlierSelection {
            pending: chosen.id,
            selection: QuotaSelection {
                actor: chosen.source.controller,
                occurrence: chosen.public_option(handle)?,
            },
        });
        plan.ready.push(chosen);
        group.remaining = group
            .remaining
            .checked_sub(1)
            .ok_or_else(|| invalid("empty quota allowance"))?;
        if group.remaining > 0 {
            plan.groups.push_front(group);
        }
        self.internal_commit_admission(plan)
    }
}

impl Admission {
    pub(super) fn observed(&self, game: &Game, perspective: Viewer) -> Result<Vec<PendingTrigger>> {
        let mut result = self
            .ready
            .iter()
            .filter_map(|pending| pending.observed(game, perspective, None))
            .collect::<Result<Vec<_>>>()?;
        for group in &self.groups {
            result.extend(
                group
                    .candidates
                    .iter()
                    .filter_map(|pending| {
                        pending.observed(game, perspective, Some(group.remaining))
                    })
                    .collect::<Result<Vec<_>>>()?,
            );
        }
        Ok(result)
    }
}
