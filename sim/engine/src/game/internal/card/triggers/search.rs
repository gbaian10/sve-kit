//! One public search fact is captured before found cards move.

use super::{
    Ability, AbilityKind, AbilityOrigin, Cause, EventPattern, EventPayload, EventSnapshotPolicy,
    Game, Result, SnapshotId, TriggerAggregation, TriggerCondition, ZoneKind, optional_payment,
    unsupported,
};
use crate::game::internal::Execution;
use crate::ir::PlayerId;

fn watches_search(ability: &Ability) -> bool {
    matches!(ability.source.origin, AbilityOrigin::Printed { .. })
        && matches!(
            ability.trigger.as_ref().map(|trigger| &trigger.on),
            Some(TriggerCondition::Event {
                pattern: EventPattern::DeckSearched {}
            })
        )
}

pub(super) fn check_header(ability: &Ability) -> Result<bool> {
    let Some(trigger) = ability.trigger.as_ref().filter(|_| watches_search(ability)) else {
        return Ok(false);
    };
    if ability.kind != AbilityKind::Triggered
        || !optional_payment::trigger_play(ability)
        || ability.active_zones != [ZoneKind::Field]
        || trigger.active_zones != [ZoneKind::Field]
        || trigger.view != EventSnapshotPolicy::AfterEntry
        || trigger.aggregation != (TriggerAggregation::PerFact {})
        || !ability.event_captures.is_empty()
        || trigger.limit.is_some()
    {
        return Err(unsupported("printed search observer header"));
    }
    Ok(true)
}

impl Game {
    pub(in crate::game::internal) fn internal_search_event(
        &mut self,
        execution: &Execution,
        player: PlayerId,
    ) -> Result<()> {
        let mut observers = Vec::new();
        for holder in self.field_ids() {
            for ability in &self.internal_printed_abilities(&holder)? {
                if ability.node.active_zones == [ZoneKind::Field] && watches_search(&ability.node) {
                    observers.push((holder.clone(), ability.clone()));
                }
            }
        }
        if observers.is_empty() {
            return Ok(());
        }
        let header = self.pending_header(
            player,
            Cause::Effect {
                execution: execution.id,
            },
            execution.ability,
            SnapshotId(self.state.ir_epoch.value()),
        )?;
        let mut pending = Vec::new();
        for (holder, ability) in observers {
            pending.push(self.timing_occurrence(
                &holder,
                ability,
                &header,
                EventPayload::DeckSearched { player },
            )?);
        }
        self.internal_admit_pending(pending)
    }
}
