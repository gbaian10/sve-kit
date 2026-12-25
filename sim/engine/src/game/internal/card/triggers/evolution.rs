//! Evolution facts are captured around the actual rule procedure, after its effective print changes.
use super::{Cause, Game, Result, SnapshotId, player_id, unsupported};
use crate::game::EventCause;
use crate::game::Frame;
use crate::game::internal::admission::PlannedAbility;
use crate::game::internal::conditions::subject as subject_condition;
use crate::game::internal::source::public_card_kind;
use crate::ir::events::subject::SubjectInformation;
use crate::ir::events::subject::{SubjectFields, SubjectFilter};
use crate::ir::{Ability, AbilityOrigin, CardKind, KeywordId};
use crate::ir::{
    Characteristics, EventPattern, EventPayload, EvolutionState, EvolveEvent, TriggerCondition,
    ZoneKind,
};
use sve_battle_contract::observation::HistoryEvent;

use crate::ir::events::subscriptions;
pub(super) fn observer_filter(ability: &Ability) -> Option<SubjectFilter> {
    if !matches!(ability.source.origin, AbilityOrigin::Printed { .. }) {
        return None;
    }
    let TriggerCondition::Event {
        pattern: EventPattern::Evolve { binding, predicate },
    } = &ability.trigger.as_ref()?.on
    else {
        return None;
    };
    SubjectFilter::parse(SubjectFields::Evolve(*binding), predicate)
}

pub(in crate::game::internal) fn ex_evolution(ability: &Ability) -> bool {
    ability.active_zones == [ZoneKind::Ex]
        && observer_filter(ability).is_some()
        && ability
            .trigger
            .as_ref()
            .is_some_and(|trigger| trigger.active_zones == [ZoneKind::Ex])
}

pub(in crate::game) struct EvolutionPlan {
    kind_before: Option<CardKind>,
    before: Option<Characteristics>,
    original_cost: Option<i64>,
    at: SnapshotId,
}

impl Game {
    fn evolution_observers(&self) -> Result<Vec<(String, Vec<PlannedAbility>)>> {
        self.field_members()
            .chain(self.zone_ids("P1", "ex"))
            .chain(self.zone_ids("P2", "ex"))
            .map(|id| {
                let zone = if self.object(id)?.zone == "ex" {
                    ZoneKind::Ex
                } else {
                    ZoneKind::Field
                };
                let abilities = self
                    .internal_printed_abilities(id)?
                    .iter()
                    .filter(|ability| {
                        ability.node.active_zones == [zone]
                            && matches!(
                                ability.node.trigger.as_ref().map(|trigger| &trigger.on),
                                Some(TriggerCondition::Event {
                                    pattern: EventPattern::Evolve { .. }
                                })
                            )
                    })
                    .cloned()
                    .collect();
                Ok((id.to_owned(), abilities))
            })
            .collect()
    }

    pub(in crate::game) fn internal_before_evolution(
        &mut self,
        holder: &str,
        form: &str,
        face: usize,
    ) -> Result<EvolutionPlan> {
        let mut plan = EvolutionPlan {
            kind_before: if self.card_runtime.is_empty() {
                None
            } else {
                public_card_kind(self.object_type(holder)?)
            },
            before: None,
            original_cost: None,
            at: SnapshotId(self.state.ir_epoch.value()),
        };
        let form = self.object(form)?;
        let interested = self.card_runtime.definitions.cards.get(&form.card).is_some_and(|program| program.card().abilities.iter().any(|a| {
            matches!(&a.node.trigger, Some(trigger) if matches!(&trigger.on, TriggerCondition::Event {pattern:EventPattern::Evolve {..}}))
                && super::printed_origin(&a.node.source.origin).is_ok_and(|(printed,_)| self.printed_face_ordinal(&form.card, printed).is_ok_and(|ordinal| ordinal==face))
        }));
        let external = self.card_runtime.definitions.cards.values().any(|program| {
            if program.compound() {
                return true;
            }
            program.card().abilities.iter().any(|ability| {
                observer_filter(&ability.node).is_some() || subscriptions::compound(&ability.node)
            })
        });
        let interested = interested
            || (external
                && self.evolution_observers()?.iter().any(|(_, abilities)| {
                    abilities.iter().any(|ability| {
                        observer_filter(&ability.node).is_some()
                            || subscriptions::compound(&ability.node)
                    })
                }));
        if !interested {
            return Ok(plan);
        }
        let reads_original_cost = self.evolution_observers()?.iter().any(|(_, abilities)| {
            abilities.iter().any(|ability| {
                observer_filter(&ability.node).is_some_and(|filter| filter.original_cost.is_some())
            })
        });
        let form_reads_original_cost = self
            .card_runtime
            .definitions
            .cards
            .get(&form.card)
            .is_some_and(|program| {
                program.card().abilities.iter().any(|ability| {
                    observer_filter(&ability.node)
                        .is_some_and(|filter| filter.original_cost.is_some())
                        && super::printed_origin(&ability.node.source.origin).is_ok_and(
                            |(printed, _)| {
                                self.printed_face_ordinal(&form.card, printed)
                                    .is_ok_and(|ordinal| ordinal == face)
                            },
                        )
                })
            });
        if reads_original_cost || form_reads_original_cost {
            plan.original_cost = Some(self.internal_printed_cost(holder)?.amount()?);
        }
        plan.before = Some(self.internal_characteristics(holder)?);
        Ok(plan)
    }

    pub(in crate::game) fn internal_evolve_event(
        &mut self,
        holder: &str,
        form: &str,
        super_evolved: bool,
        plan: EvolutionPlan,
        original_cause: &EventCause,
        frame: &Frame,
    ) -> Result<()> {
        self.internal_record_subject_event(holder, HistoryEvent::Evolve, plan.kind_before)?;
        let Some(before) = plan.before else {
            return Ok(());
        };
        let observers = self.evolution_observers()?;
        let subject_controller = player_id(&self.object(holder)?.controller)?;
        let cause = if let Some(execution) = original_cause.execution() {
            Cause::Effect { execution }
        } else if frame.decision["do"] == "evolve" {
            Cause::PlayerAction {
                player: subject_controller,
            }
        } else {
            return Err(unsupported("evolution without an admitted authority cause"));
        };
        let event = EvolveEvent {
            subject: self.internal_current_reference(holder)?,
            with: self.internal_current_reference(form)?,
            kind: if super_evolved {
                EvolutionState::SuperEvolved
            } else {
                EvolutionState::Evolved
            },
            before,
            after: self.internal_characteristics(holder)?,
        };
        let source = if matches!(cause, Cause::Effect { .. }) {
            self.card_runtime.control.active_source
        } else {
            None
        };
        let header = self.pending_header(subject_controller, cause, source, plan.at)?;
        // Q1225 classifies the evolution by the kind that began it.
        let subject = SubjectInformation {
            kind: Some(event.before.kind),
            ..SubjectInformation::from_characters(&event.after, plan.original_cost)
        };
        let mut pending = Vec::new();
        let active = player_id(self.active())?;
        for (observer, abilities) in observers {
            let controller = player_id(&self.object(&observer)?.controller)?;
            for ability in abilities {
                let eligible = if let Some(filter) = observer_filter(&ability.node) {
                    subject_condition::matches(
                        &filter,
                        &subject,
                        observer == holder,
                        controller,
                        subject_controller,
                        active,
                        false,
                    )?
                } else {
                    observer == holder
                        && (super_evolved
                            || !matches!(
                                ability.node.source.origin,
                                AbilityOrigin::Keyword {
                                    keyword: KeywordId::OnSuperEvolve,
                                    ..
                                }
                            ))
                };
                if !eligible || self.internal_trigger_forbidden(&ability.node, controller)? {
                    continue;
                }
                pending.push(self.timing_occurrence(
                    &observer,
                    ability,
                    &header,
                    EventPayload::Evolve {
                        event: Box::new(event.clone()),
                    },
                )?);
            }
        }
        self.internal_admit_pending(pending)
    }
}
