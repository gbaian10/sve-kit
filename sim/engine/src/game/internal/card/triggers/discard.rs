//! A hand source leaves its generation before observers run, so its authority is captured first.
use super::{
    Ability, AbilityKind, AbilityOrigin, Cause, EventPattern, EventPayload, EventSnapshotPolicy,
    Frame, Game, LimitSpec, PendingOccurrence, Result, RuntimeAbilitySource, SnapshotId,
    SourceInformation, TriggerAggregation, TriggerCondition, ZoneKind, invalid, optional_payment,
    player_id, unsupported,
};
use crate::game::internal::Execution;
use crate::game::internal::admission::PlannedAbility;
use crate::game::internal::conditions::subject as subject_condition;
use crate::ir::events::discard as discard_header;
use crate::ir::events::discard::DiscardFilter;
use crate::ir::events::subscriptions;
use crate::ir::{BatchPolicy, Characteristics, DiscardEvent, ObjectRef, PlayerId, RuntimeZoneRef};

fn filter(ability: &Ability) -> Option<DiscardFilter> {
    if !matches!(ability.source.origin, AbilityOrigin::Printed { .. }) {
        return None;
    }
    let TriggerCondition::Event {
        pattern: EventPattern::Discard { binding, predicate },
    } = &ability.trigger.as_ref()?.on
    else {
        return None;
    };
    DiscardFilter::parse(*binding, predicate)
}

pub(in crate::game::internal) fn hand_header(ability: &Ability) -> bool {
    ability.active_zones == [ZoneKind::Hand] && filter(ability).is_some_and(|plan| plan.itself)
}

pub(in crate::game::internal) fn cemetery_header(ability: &Ability) -> bool {
    ability.active_zones == [ZoneKind::Cemetery]
        && filter(ability).is_some_and(|plan| !plan.itself)
        && super::played::cemetery_body(ability)
}

pub(super) fn check_header(ability: &Ability) -> Result<bool> {
    let Some(plan) = filter(ability) else {
        return Ok(false);
    };
    let trigger = ability
        .trigger
        .as_ref()
        .ok_or_else(|| invalid("missing discard trigger"))?;
    let zones_allowed = if plan.itself {
        trigger.active_zones == [ZoneKind::Hand]
    } else {
        trigger.active_zones == [ZoneKind::Field]
            || (trigger.active_zones == [ZoneKind::Cemetery]
                && super::played::cemetery_body(ability))
    };
    let aggregation_allowed = trigger.aggregation == (TriggerAggregation::PerFact {})
        || (!plan.itself
            && plan.own == Some(true)
            && plan.own_turn
            && trigger.aggregation
                == (TriggerAggregation::PerBatch {
                    key: BatchPolicy::Instruction {},
                }));
    if ability.kind != AbilityKind::Triggered
        || !optional_payment::trigger_play(ability)
        || trigger.active_zones != ability.active_zones
        || !zones_allowed
        || trigger.view != EventSnapshotPolicy::BeforeExit
        || !aggregation_allowed
        || trigger
            .limit
            .is_some_and(|limit| !LimitSpec::is_triggered(limit))
    {
        return Err(unsupported("printed per-card hand discard header"));
    }
    Ok(true)
}

pub(in crate::game::internal) struct DiscardPlan(Vec<(ObjectRef, PendingOccurrence)>);

struct DiscardedCard {
    id: String,
    before: ObjectRef,
    player: PlayerId,
    characters: Characteristics,
}

pub(in crate::game) struct RuleDiscard {
    cards: Vec<DiscardedCard>,
    pending: DiscardPlan,
}

impl Game {
    fn has_discard_headers(&self) -> bool {
        self.card_runtime.definitions.cards.values().any(|program| {
            if program
                .card()
                .abilities
                .iter()
                .any(|ability| subscriptions::compound(&ability.node))
            {
                return true;
            }
            program
                .card()
                .abilities
                .iter()
                .any(|ability| filter(&ability.node).is_some())
        })
    }

    pub(in crate::game) fn internal_prepare_rule_discard(
        &mut self,
        ids: &[String],
        frame: &Frame,
    ) -> Result<RuleDiscard> {
        let mut cards = Vec::new();
        if !self.has_discard_headers() {
            return Ok(RuleDiscard {
                cards,
                pending: DiscardPlan(Vec::new()),
            });
        }
        for id in ids {
            cards.push(DiscardedCard {
                id: id.clone(),
                before: self.internal_current_reference(id)?,
                player: player_id(&self.object(id)?.controller)?,
                characters: self.internal_hand_characteristics(id)?,
            });
        }
        let actor = player_id(&frame.controller)?;
        let rule = self.rule_id(
            frame
                .cause
                .rule_number()
                .ok_or_else(|| invalid("missing discard rule"))?,
        )?;
        let pending =
            self.internal_prepare_discard_events(ids, actor, Cause::Rule { rule }, None, None)?;
        Ok(RuleDiscard { cards, pending })
    }

    pub(in crate::game) fn internal_commit_rule_discard(
        &mut self,
        plan: RuleDiscard,
    ) -> Result<()> {
        let mut events = Vec::new();
        for card in plan.cards {
            let actual = self.object(&card.id)?;
            if actual.generation == card.before.generation.0 {
                continue;
            }
            let actual_to = RuntimeZoneRef {
                player: player_id(&actual.controller)?,
                kind: super::departure_destination(&actual.zone)?,
            };
            let after = Some(self.internal_current_reference(&card.id)?);
            events.push((
                DiscardEvent {
                    card_before: card.before,
                    player: card.player,
                    characters: card.characters,
                    actual_to,
                },
                after,
            ));
        }
        self.internal_commit_discard_events(plan.pending, &events)
    }

    fn discard_observers(
        &mut self,
        id: &str,
        card_before: ObjectRef,
        player: PlayerId,
    ) -> Result<Vec<(String, PlannedAbility)>> {
        let mut observers = Vec::new();
        let mut characters = None;
        let active = player_id(self.active())?;
        let mut holders = self.field_ids();
        holders.extend(self.zone_ids("P1", "cemetery").map(str::to_owned));
        holders.extend(self.zone_ids("P2", "cemetery").map(str::to_owned));
        holders.push(id.to_owned());
        for holder in holders {
            let (card, _) = self.internal_effective_print(&holder)?;
            if !self
                .card_runtime
                .definitions
                .cards
                .get(&card)
                .is_some_and(|program| {
                    program
                        .card()
                        .abilities
                        .iter()
                        .any(|ability| filter(&ability.node).is_some())
                })
            {
                continue;
            }
            let actor = player_id(&self.object(&holder)?.controller)?;
            let source = self.internal_current_reference(&holder)?;
            let zone = match self.object(&holder)?.zone.as_str() {
                "hand" => ZoneKind::Hand,
                "cemetery" => ZoneKind::Cemetery,
                _ => ZoneKind::Field,
            };
            for ability in &self.internal_printed_abilities(&holder)? {
                let Some(plan) = filter(&ability.node) else {
                    continue;
                };
                if ability.node.active_zones != [zone]
                    || !subject_condition::discard_roles(
                        &plan,
                        player,
                        card_before,
                        source,
                        actor,
                        active,
                    )?
                {
                    continue;
                }
                if let Some(card_filter) = &plan.card {
                    if characters.is_none() {
                        characters = Some(self.internal_hand_characteristics(id)?);
                    }
                    let Some(characters) = &characters else {
                        continue;
                    };
                    if !subject_condition::discard_card(card_filter, characters)? {
                        continue;
                    }
                }
                observers.push((holder.clone(), ability.clone()));
            }
        }
        Ok(observers)
    }

    pub(in crate::game::internal) fn internal_prepare_discard_events(
        &mut self,
        members: &[String],
        cause_actor: PlayerId,
        cause: Cause,
        cause_source: Option<RuntimeAbilitySource>,
        cause_execution: Option<&Execution>,
    ) -> Result<DiscardPlan> {
        if !self.has_discard_headers() {
            return Ok(DiscardPlan(Vec::new()));
        }
        let mut candidates = Vec::new();
        let mut cause_traits = None;
        let before = SnapshotId(self.state.ir_epoch.value());
        for id in members {
            let card_before = self.internal_current_reference(id)?;
            let player = player_id(&self.object(id)?.controller)?;
            let observers = self.discard_observers(id, card_before, player)?;
            if observers.is_empty() {
                continue;
            }
            let header = self.pending_header(cause_actor, cause, cause_source, before)?;
            for (holder, ability) in observers {
                let actor = player_id(&self.object(&holder)?.controller)?;
                if let Some(by) = filter(&ability.node).and_then(|plan| plan.by) {
                    let (
                        Cause::Effect {
                            execution: execution_id,
                        },
                        Some(source),
                        Some(execution),
                    ) = (cause, cause_source, cause_execution)
                    else {
                        continue;
                    };
                    if subject_condition::controlled_by(source.controller, actor)? != by.own {
                        continue;
                    }
                    if execution.id != execution_id
                        || execution.ability != Some(source)
                        || cause_actor != source.controller
                    {
                        return Err(invalid("discard cause authority disagrees"));
                    }
                    if let Some(trait_id) = &by.trait_id {
                        if cause_traits.is_none() {
                            cause_traits = Some(execution.source_traits(self)?);
                        }
                        let Some(traits) = &cause_traits else {
                            continue;
                        };
                        if !subject_condition::traits(traits, trait_id)? {
                            continue;
                        }
                    }
                }
                let source = self.internal_card_source(&holder, ability.node.id, actor)?;
                let mut information = SourceInformation::current(self, source)?;
                if self.object(&holder)?.zone == "hand" {
                    information.seal(Some(
                        self.information_snapshot(source.holder)?.at(header.before),
                    ));
                }
                let pending =
                    self.new_pending(&holder, source, ability, information, header.clone(), None)?;
                candidates.push((card_before, pending));
            }
        }
        Ok(DiscardPlan(candidates))
    }

    pub(in crate::game::internal) fn internal_commit_discard_events(
        &mut self,
        plan: DiscardPlan,
        events: &[(DiscardEvent, Option<ObjectRef>)],
    ) -> Result<()> {
        let mut pending = Vec::new();
        for (card, mut occurrence) in plan.0 {
            if let Some((event, after)) = events.iter().find(|(event, _)| event.card_before == card)
            {
                occurrence.header.after = SnapshotId(self.state.ir_epoch.value());
                if occurrence
                    .ability
                    .node
                    .trigger
                    .as_ref()
                    .and_then(discard_header::self_event)
                    .is_some()
                {
                    let owner = player_id(&self.object(&occurrence.holder)?.owner)?;
                    occurrence.movement_after = after.filter(|_| {
                        event.actual_to
                            == RuntimeZoneRef {
                                player: owner,
                                kind: ZoneKind::Cemetery,
                            }
                    });
                    if let Some(disclosed) = occurrence.movement_after {
                        occurrence
                            .information
                            .disclose_move(self, &occurrence.holder, disclosed);
                        occurrence.origin = occurrence.information.origin().clone();
                    }
                }
                occurrence.timing = Some(EventPayload::Discard {
                    event: event.clone(),
                });
                pending.push(occurrence);
            }
        }
        self.internal_admit_pending(pending)
    }
}
