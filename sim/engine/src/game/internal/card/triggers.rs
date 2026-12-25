//! Authority occurrences share one queue and return to state-based checks after each play.
use super::super::Slot;
use super::super::history_turn::subject_count_at;
use super::super::observation::EffectOrigin;
#[cfg(feature = "runner")]
use crate::game::EventCause;
use crate::game::movement::MovementDestinations;
use crate::game::object_table::ObjectSnapshot;
use crate::game::player::PendingChoice;
use crate::game::player::Viewer;
use crate::game::player::events::{
    ActionDetails, ActionEvent, ActionKind, EventKind, PendingCancelReason,
};
use crate::game::player::observation::EffectSource;
use crate::game::player::observation::PendingTrigger;
use crate::game::player::observation::TriggerTiming;
use crate::game::turn_state::TurnPhase;
use crate::ir::events::fusion::material_filter;
use crate::ir::events::timing::leave_filter;
use crate::ir::optional_payment;
use crate::ir::{HistoryCount, LimitSpec, ScopeId};

use super::super::source::{SourceInformation, SourceSnapshot};
use super::super::{Answer, DecisionToken, DecisionView, InputDomain, player_id};
use super::{
    Ability, AbilityKind, AbilityOrigin, CardPlay, Context, Game, Located, PlayerId, Result,
    RuntimeAbilitySource, ZoneKind, invalid, printed_origin, unsupported,
};
use crate::game::{Frame, Object, Zone};
use crate::ir::events::damage::DamageFilter;
use crate::ir::events::discard::DiscardFilter;
use crate::ir::events::played::{PlayedFilter, filter as played_filter};
use crate::ir::events::subject::SubjectFilter;
use crate::ir::events::subscriptions;
use crate::ir::{
    BatchId, Cause, DecisionId, EventHeader, EventId, EventPattern, EventPayload,
    EventSnapshotPolicy, ExecutionId, GameTime, KeywordId, LeaveFieldEvent, ObjectRef,
    OriginFactId, Phase, RuleId, RuntimeVisibility, RuntimeZoneRef, SnapshotId, Timestamp,
    TriggerAggregation, TriggerCondition, TriggerSpec, TurnId,
};

mod ability;
mod banish;
mod change;
pub(in crate::game::internal) mod delayed;
mod dice;
mod discard;
mod draw;
mod drive;
mod equipment;
mod fusion;
mod hand_reveal;
mod limit_break;
mod search;
pub(in crate::game::internal) use banish::hand_header as hand_banish;
pub(in crate::game::internal) use discard::cemetery_header as cemetery_discard;
pub(in crate::game::internal) use discard::hand_header as hand_discard;
pub(in crate::game::internal) use entry::cemetery_header as cemetery_entry;
pub(in crate::game::internal) use entry::ex_header as ex_entry;
pub(in crate::game::internal) use equipment::check_header as equipment_header;
pub(in crate::game::internal) use hand_reveal::check_header as hand_reveal_header;
mod entry;
pub(in crate::game::internal) mod event_operand;
mod evolution;
mod ex_departure;
pub(in crate::game::internal::card) use ex_departure::observes_ex_departure;
mod mill;
mod movement;
pub(in crate::game::internal) use evolution::ex_evolution;
pub(in crate::game::internal) use movement::ex_self_entry;
pub(in crate::game::internal) use movement::observer as movement_observer;
mod occurrence;
mod played;
mod quota;
mod race;
mod subject;
mod targeted;
mod timing;
pub(in crate::game::internal) use quota::Admission;
pub use quota::{QuotaDomain, QuotaSelection};

/// The event filters an admitted definition is matched with, parsed once when it is planned
/// instead of on every event its observers scan.
pub(in crate::game::internal) struct ObserverFilters {
    pub(in crate::game::internal) damage: Option<DamageFilter>,
    pub(in crate::game::internal) entry: Option<SubjectFilter>,
    pub(in crate::game::internal) movement: Option<SubjectFilter>,
    pub(in crate::game::internal) played: Option<PlayedFilter>,
    pub(in crate::game::internal) discard: Option<DiscardFilter>,
    /// The definition or one ability it grants observes card plays.
    pub(in crate::game::internal) observes_play: bool,
}

fn damage_filter(ability: &Ability) -> Option<DamageFilter> {
    let TriggerCondition::Event {
        pattern: EventPattern::Damage { binding, predicate },
    } = &ability.trigger.as_ref()?.on
    else {
        return None;
    };
    DamageFilter::parse(*binding, predicate)
}

impl ObserverFilters {
    /// `None` when the definition has none of these filters.
    pub(in crate::game::internal) fn parse(ability: &Ability) -> Option<Self> {
        let played = played_filter(ability);
        let filters = Self {
            damage: damage_filter(ability),
            entry: entry::filter(ability),
            movement: movement::filter(ability),
            observes_play: played.is_some() || played::grants_play_observer(ability),
            played,
            discard: discard::filter(ability),
        };
        (filters.damage.is_some()
            || filters.entry.is_some()
            || filters.movement.is_some()
            || filters.played.is_some()
            || filters.discard.is_some()
            || filters.observes_play)
            .then_some(filters)
    }
}

/// Only question-scoped handles and already public information reach a player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingOption {
    /// Handle valid only with the current question token.
    pub handle: u64,
    /// Catalogue identity disclosed by the occurrence, independent of its current location.
    pub card: String,
    /// Printed line coordinate identifying the public ability on this card.
    pub line: u64,
    /// Public event kind, with no physical source or snapshot identity.
    pub event: String,
}

#[derive(Clone, Debug)]
pub(in crate::game::internal) struct PendingOccurrence {
    origin: EffectOrigin,
    id: u64,
    holder: String,
    source: RuntimeAbilitySource,
    ability: super::admission::PlannedAbility,
    information: SourceInformation,
    subject_information: Option<SourceSnapshot>,
    header: EventHeader,
    leave: Option<LeaveFieldEvent>,
    movement_after: Option<ObjectRef>,
    card: String,
    timing: Option<EventPayload>,
    source_position: u64,
    captures: Vec<((ScopeId, u64), Slot)>,
    installed: bool,
    #[cfg(feature = "runner")]
    entry_cause: Option<EventCause>,
}

#[derive(Clone)]
struct PendingSource {
    reference: RuntimeAbilitySource,
    information: SourceInformation,
    card: String,
    position: u64,
}

pub(in crate::game) struct DeparturePlan {
    history: Vec<super::super::SubjectHistoryFact>,
    updates: Vec<PendingSourceDeparture>,
    departures: Vec<(PendingOccurrence, ObjectSnapshot)>,
}

// Equipment erasure follows its host move after departure sources have been committed.
struct PendingSourceDeparture {
    pending: u64,
    information: SourceSnapshot,
    departing: String,
    generation: u64,
    subject: bool,
}

pub(in crate::game::internal) fn phase_in_zone(ability: &Ability, zone: ZoneKind) -> bool {
    ability.kind == AbilityKind::Triggered
        && matches!(ability.source.origin, AbilityOrigin::Printed { .. })
        && ability.active_zones == [zone]
        && ability.trigger.as_ref().is_some_and(|trigger| {
            trigger.active_zones == [zone]
                && matches!(
                    trigger.on,
                    TriggerCondition::Event {
                        pattern: EventPattern::Phase { .. }
                    }
                )
        })
}

pub(super) fn check_header(ability: &Ability) -> Result<()> {
    if subscriptions::compound(ability) {
        for branch in subscriptions::alternatives(ability) {
            check_header(&branch)?;
        }
        return Ok(());
    }
    if matches!(
        ability.source.origin,
        AbilityOrigin::Keyword {
            keyword: KeywordId::Fanfare,
            ..
        }
    ) {
        return super::fanfare::check_header(ability);
    }
    if fusion::check_header(ability)?
        || ability::check_header(ability)?
        || banish::check_header(ability)?
        || discard::check_header(ability)?
        || hand_reveal::check_header(ability)?
        || draw::check_header(ability)?
        || search::check_header(ability)?
        || drive::check_header(ability)?
        || dice::check_header(ability)?
        || equipment::check_header(ability)?
        || limit_break::check_header(ability)?
        || mill::check_header(ability)?
        || ex_departure::check_header(ability)?
        || change::check_header(ability)?
        || movement::check_header(ability)?
        || entry::check_header(ability)?
        || timing::check_header(ability)?
        || played::check_header(ability)?
        || race::check_header(ability)?
    {
        return Ok(());
    }
    let Some(trigger) = &ability.trigger else {
        return Err(unsupported("missing trigger"));
    };
    let TriggerCondition::Event {
        pattern: EventPattern::LeaveField { binding, .. },
    } = &trigger.on
    else {
        return Err(unsupported("trigger pattern"));
    };
    if !matches!(&ability.source.origin, AbilityOrigin::Keyword { keyword: KeywordId::Lastword, origin }
        if matches!(origin.as_ref(), AbilityOrigin::Printed { .. }))
        || ability.kind != AbilityKind::Triggered
        || !optional_payment::trigger_play(ability)
        || trigger.active_zones != [ZoneKind::Field]
        || trigger.view != EventSnapshotPolicy::BeforeExit
        || trigger
            .limit
            .is_some_and(|limit| !LimitSpec::is_triggered(limit))
        || trigger.aggregation != (TriggerAggregation::PerFact {})
        || trigger.on != TriggerSpec::lastword(*binding).on
    {
        return Err(unsupported("printed self LeaveField to Cemetery Lastword"));
    }
    Ok(())
}

const fn is_lastword(ability: &Ability) -> bool {
    matches!(
        ability.source.origin,
        AbilityOrigin::Keyword {
            keyword: KeywordId::Lastword,
            ..
        }
    )
}

impl Game {
    pub(in crate::game) fn observed_pending(
        &self,
        perspective: Viewer,
    ) -> Result<Vec<PendingTrigger>> {
        let mut result = self
            .card_runtime
            .control
            .pending
            .iter()
            .filter_map(|pending| pending.observed(self, perspective, None))
            .collect::<Result<Vec<_>>>()?;
        if let Some(admission) = &self.card_runtime.control.admission {
            result.extend(admission.observed(self, perspective)?);
        }
        Ok(result)
    }

    fn pending_header(
        &mut self,
        actor: PlayerId,
        cause: Cause,
        source: Option<RuntimeAbilitySource>,
        before: SnapshotId,
    ) -> Result<EventHeader> {
        self.take_ir_epoch("IR epoch exhausted")?;
        let id = self.state.ir_epoch.value();
        Ok(EventHeader {
            id: EventId(id),
            origin: OriginFactId(id),
            batch: Some(BatchId(before.0)),
            execution: if let Cause::Effect { execution } = cause {
                Some(execution)
            } else {
                None
            },
            cause,
            actor,
            source,
            time: GameTime {
                turn: TurnId(self.state.schedule.current()?),
                phase: match self.state.turn.phase() {
                    Some(TurnPhase::End) => Phase::End,
                    Some(TurnPhase::Start) => Phase::Start,
                    _ => Phase::Main,
                },
                point: Timestamp(id),
            },
            before,
            after: SnapshotId(id),
            receipt: None,
            visibility: RuntimeVisibility::Public {},
        })
    }

    fn new_pending(
        &mut self,
        holder: &str,
        source: RuntimeAbilitySource,
        ability: super::admission::PlannedAbility,
        information: SourceInformation,
        header: EventHeader,
        leave: Option<LeaveFieldEvent>,
    ) -> Result<PendingOccurrence> {
        let source = self.pending_source(holder, source, information)?;
        self.pending_from_source(holder, source, ability, header, leave)
    }

    fn pending_source(
        &self,
        holder: &str,
        reference: RuntimeAbilitySource,
        information: SourceInformation,
    ) -> Result<PendingSource> {
        let (card, _) = self.internal_effective_print(holder)?;
        let position = self
            .zone_ids(
                super::seat_name(reference.controller)?,
                &self.object(holder)?.zone,
            )
            .position(|id| id == holder)
            .ok_or_else(|| invalid("trigger source has no public position"))?;
        Ok(PendingSource {
            reference,
            information,
            card,
            position: u64::try_from(position)
                .map_err(invalid)?
                .checked_add(1)
                .ok_or_else(|| invalid("source position overflow"))?,
        })
    }

    fn pending_from_source(
        &mut self,
        holder: &str,
        source: PendingSource,
        ability: super::admission::PlannedAbility,
        header: EventHeader,
        leave: Option<LeaveFieldEvent>,
    ) -> Result<PendingOccurrence> {
        self.card_runtime.control_mut().next_pending = self
            .card_runtime
            .control
            .next_pending
            .checked_add(1)
            .ok_or_else(|| invalid("pending identities exhausted"))?;
        let origin = source.information.origin().clone();
        let mut pending = PendingOccurrence {
            origin,
            id: self.card_runtime.control.next_pending,
            holder: holder.into(),
            source: source.reference,
            ability,
            information: source.information,
            subject_information: None,
            header,
            leave,
            movement_after: None,
            card: source.card,
            timing: None,
            captures: vec![],
            installed: false,
            #[cfg(feature = "runner")]
            entry_cause: None,
            source_position: source.position,
        };
        if pending.leave.is_some() {
            pending.capture_subject_information(self)?;
        }
        Ok(pending)
    }

    fn departure_cause(&mut self, id: &str, frame: &Frame) -> Result<Cause> {
        let cause = if let Some(execution) = frame.cause.execution() {
            Cause::Effect { execution }
        } else {
            let rule = frame
                .movement_rules
                .get(id)
                .copied()
                .or_else(|| frame.cause.rule_number())
                .ok_or_else(|| unsupported("departure without authority cause"))?;
            Cause::Rule {
                rule: self.rule_id(rule)?,
            }
        };
        Ok(cause)
    }

    /// Rule identities are allocated only by this authority map, never from caller numbers.
    fn rule_id(&mut self, rule: &str) -> Result<RuleId> {
        let next = RuleId(
            u64::try_from(self.card_runtime.rule_ids.len())
                .map_err(invalid)?
                .checked_add(1)
                .ok_or_else(|| invalid("rule identities exhausted"))?,
        );
        Ok(*self
            .card_runtime
            .rule_ids
            .entry(rule.into())
            .or_insert(next))
    }

    fn printed_departures(
        &self,
        object: &Object,
        to: &str,
    ) -> Result<Vec<super::super::grant::EffectiveAbility>> {
        if !self.internal_has_granted_definitions()
            && !self.card_runtime.definitions.cards.values().any(|program| {
                program.card().abilities.iter().any(|ability| {
                    matches!(
                        ability.node.trigger.as_ref().map(|trigger| &trigger.on),
                        Some(TriggerCondition::Event {
                            pattern: EventPattern::LeaveField { .. }
                        })
                    )
                })
            })
        {
            return Ok(Vec::new());
        }
        let abilities = self.internal_effective_abilities(&object.id)?;
        let own_turn = object.controller == self.active();
        Ok(abilities
            .iter()
            .filter(|a| {
                if is_lastword(&a.node) {
                    return to == "cemetery";
                }
                if movement::observer(a, true) {
                    return false;
                }
                let Some(TriggerSpec {
                    on:
                        TriggerCondition::Event {
                            pattern: EventPattern::LeaveField { binding, predicate },
                        },
                    ..
                }) = &a.node.trigger
                else {
                    return false;
                };
                leave_filter(*binding, predicate).is_some_and(|own| !own || own_turn)
            })
            .cloned()
            .collect())
    }

    fn pending_source_departures(
        &self,
        ids: &[String],
        destinations: &MovementDestinations<'_>,
    ) -> Result<Vec<PendingSourceDeparture>> {
        let mut updates = Vec::new();
        for pending in &self.card_runtime.control.pending {
            if let Some(EventPayload::EnterField { event }) = &pending.timing
                && pending.subject_information.is_some()
            {
                for id in ids {
                    let object = self.object(id)?;
                    if object.zone == "field"
                        && object.generation == event.object.generation.0
                        && self.state.ir_objects.get(id) == Some(&event.object.id.0)
                        && destinations.get(id).is_some_and(|to| *to != Zone::Field)
                    {
                        updates.push(PendingSourceDeparture {
                            pending: pending.id,
                            information: self.information_snapshot(event.object)?,
                            departing: id.clone(),
                            generation: object.generation,
                            subject: true,
                        });
                    }
                }
            }
            if pending.installed {
                continue;
            }
            let departing = if ids.contains(&pending.holder)
                && destinations.get(&pending.holder).is_some_and(|to| {
                    self.object(&pending.holder).is_ok_and(|object| {
                        object.zone != to.name()
                            && object.generation == pending.source.holder.generation.0
                    })
                }) {
                self.object(&pending.holder).ok()
            } else {
                pending
                    .information
                    .departing_equipment_host(self, &pending.holder, ids)
                    .filter(|host| {
                        destinations
                            .get(&host.id)
                            .is_some_and(|to| *to != Zone::Field)
                    })
            };
            if let Some(departing) = departing {
                updates.push(PendingSourceDeparture {
                    pending: pending.id,
                    information: pending.information.snapshot(self, pending.source)?,
                    departing: departing.id.clone(),
                    generation: departing.generation,
                    subject: false,
                });
            }
        }
        Ok(updates)
    }

    pub(in crate::game) fn internal_before_departures(
        &mut self,
        ids: &[String],
        destinations: &MovementDestinations<'_>,
        side: Option<&str>,
        frame: &Frame,
    ) -> Result<DeparturePlan> {
        let mut plan = DeparturePlan {
            history: Vec::new(),
            updates: self.pending_source_departures(ids, destinations)?,
            departures: Vec::new(),
        };
        let before = SnapshotId(self.state.ir_epoch.value());
        for id in ids {
            plan.history.extend(self.internal_departure_history(
                id,
                destinations.get(id).copied().map(Zone::name),
                frame,
            )?);
            let object = self.object_snapshot(id)?;
            let observed = self.movement_departures(id, destinations, before, side, frame)?;
            let mut observed_header = observed.first().map(|pending| pending.header.clone());
            for pending in observed {
                plan.departures.push((pending, object.clone()));
            }
            let delayed_destination = destinations.get(id).copied().map_or("", Zone::name);
            let delayed = self.delayed_departures(
                &object,
                delayed_destination,
                before,
                frame,
                observed_header.as_ref(),
            )?;
            if observed_header.is_none() {
                observed_header = delayed.first().map(|pending| pending.header.clone());
            }
            for pending in delayed {
                plan.departures.push((pending, object.clone()));
            }
            let Some(destination) = destinations.get(id).copied().map(Zone::name) else {
                continue;
            };
            if object.zone != "field" || destination == "field" {
                continue;
            }
            let abilities = self.printed_departures(&object, destination)?;
            let Some(first) = abilities.first() else {
                continue;
            };
            // Only a subscribed departure needs a typed destination; other moves stay as before.
            let to = departure_destination(destination)?;
            let actor = player_id(&object.controller)?;
            let effect_source = self.card_runtime.control.active_source;
            let cause = self.departure_cause(id, frame)?;
            let holder = self.internal_effective_source(id, first)?;
            let snapshot = self.information_snapshot(holder.holder)?.at(before);
            let header = if let Some(header) = observed_header {
                header
            } else {
                self.pending_header(
                    effect_source.map_or(player_id(self.active())?, |source| source.controller),
                    cause,
                    if matches!(cause, Cause::Rule { .. }) {
                        None
                    } else {
                        effect_source
                    },
                    snapshot.view().snapshot,
                )?
            };
            for ability in abilities {
                let source = self.internal_effective_source(id, &ability)?;
                let provider = ability
                    .grant
                    .as_ref()
                    .map(|origin| origin.provider().card.clone());
                let mut information = SourceInformation::current(self, source)?;
                information.seal(Some(snapshot.clone()));
                let leave = LeaveFieldEvent {
                    object_before: source.holder,
                    controller: actor,
                    lki: snapshot.view(),
                    to: RuntimeZoneRef {
                        player: player_id(&object.owner)?,
                        kind: to,
                    },
                };
                let mut occurrence = self.new_pending(
                    id,
                    source,
                    ability.definition,
                    information,
                    header.clone(),
                    Some(leave),
                )?;
                if let Some(provider) = provider {
                    occurrence.card = provider;
                }
                plan.departures.push((occurrence, object.clone()));
            }
        }
        Ok(plan)
    }

    pub(in crate::game) fn internal_commit_departures(
        &mut self,
        plan: DeparturePlan,
    ) -> Result<()> {
        self.internal_commit_subject_history(plan.history)?;
        if plan.updates.is_empty() && plan.departures.is_empty() {
            return Ok(());
        }
        self.take_ir_epoch("IR epoch exhausted")?;
        let after = SnapshotId(self.state.ir_epoch.value());
        for update in plan.updates {
            if ((update.subject && !self.state.objects.contains_key(&update.departing))
                || self
                    .state
                    .objects
                    .get(&update.departing)
                    .is_some_and(|current| current.generation != update.generation))
                && let Some(pending) = self
                    .card_runtime
                    .control_mut()
                    .pending
                    .iter_mut()
                    .find(|pending| pending.id == update.pending)
            {
                if update.subject {
                    pending.subject_information = Some(update.information);
                } else {
                    pending.information.seal(Some(update.information));
                }
            }
        }
        let mut admitted = Vec::new();
        for (mut pending, previous) in plan.departures {
            if self.object(&previous.id)?.generation == previous.generation {
                return Err(invalid("departure did not commit"));
            }
            pending.header.after = after;
            if pending.leave.is_some() {
                pending.movement_after = Some(self.internal_current_reference(&previous.id)?);
            }
            admitted.push(pending);
        }
        self.internal_admit_pending(admitted)
    }

    /// Prepare one authority-owned pending-order question after all rule processing is stable.
    ///
    /// # Errors
    /// Rejects a busy execution or a required check timing without changing its input question.
    pub fn internal_pending_choice(&mut self) -> Result<Option<DecisionView>> {
        if !self.card_runtime.unadmitted.is_empty() {
            return Err(unsupported(
                "evolution resource printed abilities are not admitted",
            ));
        }
        if self.typed.is_some()
            || self.card_runtime.control.checkpoint.is_some()
            || !self.prepared.is_empty()
        {
            return Err(invalid("pending choice is not at a stable check timing"));
        }
        if let Some((question, _)) = &self.card_runtime.control.question {
            return Ok(Some(question.clone()));
        }
        if !self.card_runtime.has_pending() {
            return Ok(None);
        }
        let before = self.clone();
        let result = self.prepare_pending_order();
        if result.is_err() {
            let high = self.state.ir_epoch.value();
            *self = before;
            self.raise_ir_epoch(high);
        }
        result
    }

    fn prepare_pending_order(&mut self) -> Result<Option<DecisionView>> {
        if self.state.game.is_some() {
            self.card_runtime.control_mut().pending.clear();
            return Ok(None);
        }
        if let Some((actor, domain)) = self.internal_quota_domain()? {
            return self
                .pending_question(actor, InputDomain::TriggerQuota(domain), Vec::new())
                .map(Some);
        }
        let active = player_id(self.active())?;
        let actor = if self
            .card_runtime
            .control
            .pending
            .iter()
            .any(|pending| pending.source.controller == active)
        {
            active
        } else if let Some(pending) = self.card_runtime.control.pending.first() {
            pending.source.controller
        } else {
            return Ok(None);
        };
        let members = self
            .card_runtime
            .control
            .pending
            .iter()
            .filter(|pending| pending.source.controller == actor)
            .map(|pending| pending.id)
            .collect::<Vec<_>>();
        let options = self
            .card_runtime
            .control
            .pending
            .iter()
            .filter(|pending| pending.source.controller == actor)
            .enumerate()
            .map(|(index, pending)| {
                pending.public_option(
                    u64::try_from(index)
                        .map_err(invalid)?
                        .checked_add(1)
                        .ok_or_else(|| invalid("pending handles exhausted"))?,
                )
            })
            .collect::<Result<Vec<_>>>()?;
        self.pending_question(actor, InputDomain::Pending(options), members)
            .map(Some)
    }

    fn pending_question(
        &mut self,
        actor: PlayerId,
        domain: InputDomain,
        members: Vec<u64>,
    ) -> Result<DecisionView> {
        self.take_ir_epoch("IR epoch exhausted")?;
        let question = DecisionView {
            actor,
            token: DecisionToken {
                execution: ExecutionId(self.state.ir_epoch.value()),
                decision: DecisionId(0),
                epoch: self.state.ir_epoch.value(),
            },
            domain,
        };
        self.card_runtime.control_mut().question = Some((question.clone(), members));
        Ok(question)
    }

    fn answer_pending_quota(
        &mut self,
        answer: &Answer,
        count: usize,
        validated: &mut bool,
    ) -> Result<CardPlay> {
        let Answer::TriggerQuota(handle) = answer else {
            return Err(invalid("wrong quota answer"));
        };
        if !usize::try_from(*handle).is_ok_and(|handle| handle > 0 && handle <= count) {
            return Err(invalid("unknown quota handle"));
        }
        *validated = true;
        let before = self.clone();
        let result = (|| {
            self.internal_quota_answer(*handle)?;
            self.card_runtime.control_mut().question = None;
            self.internal_pending_choice()?
                .map(CardPlay::Awaiting)
                .ok_or_else(|| invalid("quota admission produced no pending occurrence"))
        })();
        if result.is_err() {
            let high = self.state.ir_epoch.value();
            *self = before;
            self.raise_ir_epoch(high);
        }
        result
    }

    pub(super) fn answer_internal_pending(
        &mut self,
        actor: PlayerId,
        token: DecisionToken,
        answer: &Answer,
        validated: &mut bool,
    ) -> Result<CardPlay> {
        let (question, members) = self
            .card_runtime
            .control
            .question
            .as_ref()
            .ok_or_else(|| invalid("no pending-order question"))?;
        if question.actor != actor || question.token != token {
            return Err(invalid("wrong actor or stale pending token"));
        }
        if let InputDomain::TriggerQuota(domain) = &question.domain {
            let count = domain.candidates.len();
            return self.answer_pending_quota(answer, count, validated);
        }
        let Answer::Pending(handle) = answer else {
            return Err(invalid("wrong pending answer"));
        };
        let index = usize::try_from(
            handle
                .checked_sub(1)
                .ok_or_else(|| invalid("unknown pending handle"))?,
        )
        .map_err(invalid)?;
        let id = *members
            .get(index)
            .ok_or_else(|| invalid("unknown pending handle"))?;
        let position = self
            .card_runtime
            .control
            .pending
            .iter()
            .position(|pending| pending.id == id && pending.source.controller == actor)
            .ok_or_else(|| invalid("pending is no longer selectable"))?;
        *validated = true;
        let before = self.clone();
        let published = before.published_knowledge();
        let pending = self.card_runtime.control_mut().pending.remove(position);
        self.card_runtime.control_mut().question = None;
        let result = (|| {
            self.check_internal_fixture()?;
            self.check_internal_resources()?;
            if pending.header.after.0 < pending.header.before.0
                || pending.leave.is_some_and(|leave| {
                    leave.lki.snapshot != pending.header.before
                        || leave.object_before != leave.lki.object
                })
            {
                return Err(invalid("pending event and source proof disagree"));
            }
            pending.information.snapshot(self, pending.source)?;
            let context = Context {
                source: pending.holder.clone(),
                generation: pending.source.holder.generation,
                controller: pending.source.controller,
            };
            let mut execution = self.new_card_execution(context, Some(&pending.ability))?;
            #[cfg(feature = "runner")]
            if let Ok((_, line)) = printed_origin(&pending.ability.node.source.origin) {
                let ability = serde_json::json!({"source":pending.holder,"line":line.0});
                self.referee_trace_execution(execution.id.0, Some(ability));
            }
            execution.event_reads = super::super::event_reads::EventReads::capture(
                pending.ability.node.trigger.as_ref(),
                pending.timing.as_ref(),
                pending.leave,
                pending.movement_after,
                pending.subject_information.as_ref(),
            )?;
            execution.slots.extend(pending.captures.clone());
            execution.ability = Some(pending.source);
            execution.trigger_occurrence = Some(pending.id);
            execution.source_information = Some(pending.information.into());
            self.run_card_play(execution, &pending.ability, &published)
        })();
        if matches!(result, Err(crate::EngineFailure::IllegalPlay(_))) {
            let high = self.state.ir_epoch.value();
            *self = before;
            self.raise_ir_epoch(high);
            self.internal_cancel_occurrence(id, token.execution, PendingCancelReason::Rule);
            return Ok(CardPlay::Cancelled);
        }
        self.finish_card_attempt(before, result)
    }

    pub(super) fn internal_cancel_occurrence(
        &mut self,
        id: u64,
        checkpoint: ExecutionId,
        reason: PendingCancelReason,
    ) {
        if self.player_events.active() {
            let restored = self
                .typed
                .as_ref()
                .and_then(|execution| execution.origin.as_deref())
                .unwrap_or(self);
            let occurrence = self
                .card_runtime
                .control
                .pending
                .iter()
                .chain(&restored.card_runtime.control.pending)
                .find(|candidate| candidate.id == id);
            if let Some(occurrence) = occurrence {
                let views = [Viewer::P1, Viewer::P2]
                    .map(|viewer| Ok(occurrence.event(self, viewer, Some(reason))));
                self.record_player_pending_views(views);
            }
        }
        self.typed = None;
        self.card_runtime
            .control_mut()
            .pending
            .retain(|candidate| candidate.id != id);
        self.card_runtime.control_mut().question = None;
        self.card_runtime.control_mut().checkpoint = Some(checkpoint);
    }
}

impl PendingOccurrence {
    fn event(
        &self,
        game: &Game,
        viewer: Viewer,
        cancelled: Option<PendingCancelReason>,
    ) -> Option<EventKind> {
        let mut source = self.visible_source(game, viewer)?;
        source.holder = None;
        let (kind, details) = cancelled.map_or_else(
            || {
                (
                    ActionKind::TriggerPending,
                    ActionDetails::TriggerPending(self.observed_timing()),
                )
            },
            |reason| {
                (
                    ActionKind::PendingCancelled,
                    ActionDetails::PendingCancelled(reason),
                )
            },
        );
        Some(EventKind::Action(ActionEvent {
            kind,
            player: super::super::fact_log::viewer(self.source.controller),
            subjects: Vec::new(),
            source: Some(source),
            numbers: Vec::new(),
            name: None,
            face_up: None,
            details: Some(details),
        }))
    }

    fn visible_source(&self, game: &Game, perspective: Viewer) -> Option<EffectSource> {
        if perspective.player() != self.source.controller && !self.information.publicly_identified()
        {
            return None;
        }
        self.origin.observed(game, perspective)
    }

    fn observed_timing(&self) -> Option<TriggerTiming> {
        self.timing
            .as_ref()
            .map(trigger_timing)
            .or_else(|| self.leave.map(|_| TriggerTiming::LeaveField))
    }

    fn observed(
        &self,
        game: &Game,
        perspective: Viewer,
        remaining: Option<u64>,
    ) -> Option<Result<PendingTrigger>> {
        use crate::game::player::observation::viewer;
        let source = self.visible_source(game, perspective)?;
        let timing = self.observed_timing();
        Some((|| {
            Ok(PendingTrigger {
                source,
                controller: viewer(super::seat_name(self.source.controller)?)?,
                timing: timing.ok_or_else(|| invalid("missing pending timing"))?,
                admission_remaining: remaining
                    .filter(|_| perspective.player() == self.source.controller),
            })
        })())
    }

    fn capture_history(&mut self, game: &Game) -> Result<()> {
        use crate::ir::history_turn::{
            HistoryPlan, evolution_capture_header, evolution_capture_query,
        };
        use crate::ir::{Capture, CaptureTime, EventContext, Int};
        if self.ability.node.event_captures.is_empty() {
            return Ok(());
        }
        if !evolution_capture_header(&self.ability.node)
            || !matches!(self.timing, Some(EventPayload::Evolve { .. }))
        {
            return Err(unsupported("event history capture header"));
        }
        let trigger = self
            .ability
            .node
            .trigger
            .as_ref()
            .ok_or_else(|| invalid("event history trigger"))?;
        for capture in &self.ability.node.event_captures {
            let query = evolution_capture_query(
                capture,
                CaptureTime::AtEvent {
                    event: EventContext::Trigger {},
                    policy: trigger.view,
                },
            )
            .ok_or_else(|| unsupported("event history capture value"))?;
            let Some(HistoryPlan::Subject { event, filter }) = HistoryPlan::compile(query) else {
                return Err(unsupported("event history capture value"));
            };
            let count = subject_count_at(
                game,
                Some(self.source),
                self.source.controller,
                event,
                &filter,
                HistoryCount::Facts,
                None,
            )?;
            let (key, slot) = match capture {
                Capture::Integer { into, .. } => (
                    into.binding.key(),
                    Slot::Integer(Int(i64::try_from(count.0).map_err(invalid)?)),
                ),
                Capture::Natural { into, .. } => (into.binding.key(), Slot::Natural(count)),
                _ => return Err(unsupported("event history capture type")),
            };
            self.captures.push((key, slot));
        }
        Ok(())
    }

    pub(super) fn capture_subject_information(&mut self, game: &Game) -> Result<()> {
        let object_event = matches!(
            self.timing,
            Some(EventPayload::EnterField { .. } | EventPayload::LeaveField { .. })
        ) || self.leave.is_some();
        if !object_event || !self.ability.reads_subject_snapshot() {
            return Ok(());
        }
        self.subject_information = Some(match (&self.timing, self.leave.as_ref()) {
            (Some(EventPayload::EnterField { event }), _) => {
                game.information_snapshot(event.object)?
            }
            (Some(EventPayload::LeaveField { event }), _) | (_, Some(event)) => game
                .information_snapshot(event.object_before)?
                .at(event.lki.snapshot),
            _ => return Err(unsupported("numeric or copied-name event snapshot")),
        });
        Ok(())
    }

    pub(in crate::game::internal) fn player_option(
        &self,
        game: &Game,
        actor: Viewer,
        option: &PendingOption,
    ) -> PendingChoice {
        PendingChoice {
            handle: option.handle,
            card: option.card.clone(),
            line: option.line,
            event: option.event.clone(),
            occurrence: occurrence::player_event_context(self),
            source: self.origin.observed(game, actor),
        }
    }

    fn public_option(&self, handle: u64) -> Result<PendingOption> {
        Ok(PendingOption {
            handle,
            card: self.card.clone(),
            line: printed_origin(&self.ability.node.source.origin)?.1.0,
            event: if matches!(&self.timing, Some(EventPayload::Fused { .. }))
                && material_filter(&self.ability.node).is_some()
            {
                "Fused as material".into()
            } else if let Some(event) = &self.timing {
                timing::public_event(event, self.source_position)?
            } else if self.leave.is_some() {
                format!("LeaveField from field slot {}", self.source_position)
            } else {
                // Every producer, including Fanfare, now stores its public event payload.
                return Err(invalid("pending occurrence without a public event"));
            },
        })
    }
}

fn departure_destination(destination: &str) -> Result<ZoneKind> {
    match destination {
        "cemetery" => Ok(ZoneKind::Cemetery),
        "hand" => Ok(ZoneKind::Hand),
        "deck" => Ok(ZoneKind::Deck),
        "banish" => Ok(ZoneKind::Banish),
        "ex" => Ok(ZoneKind::Ex),
        _ => Err(unsupported("departure destination")),
    }
}

const fn trigger_timing(event: &EventPayload) -> TriggerTiming {
    use crate::game::player::observation::TriggerTiming;
    match event {
        EventPayload::EnterField { .. } => TriggerTiming::EnterField,
        EventPayload::EnterEx { .. } => TriggerTiming::EnterEx,
        EventPayload::LeaveField { .. } => TriggerTiming::LeaveField,
        EventPayload::Attack { .. } => TriggerTiming::Attack,
        EventPayload::Evolve { .. } => TriggerTiming::Evolve,
        EventPayload::Phase { .. } => TriggerTiming::Phase,
        EventPayload::StatChange { .. } => TriggerTiming::StatChange,
        EventPayload::Posture { .. } => TriggerTiming::Posture,
        EventPayload::Destroy { .. } => TriggerTiming::Destroy,
        EventPayload::UbActivated { .. } => TriggerTiming::UnionBurst,
        EventPayload::Fused { .. } => TriggerTiming::Fusion,
        EventPayload::Play { .. } => TriggerTiming::Play,
        EventPayload::Targeted { .. } => TriggerTiming::Targeted,
        EventPayload::Resolve { .. } => TriggerTiming::Resolve,
        EventPayload::Payment { .. } => TriggerTiming::Payment,
        EventPayload::CounterChange { .. } => TriggerTiming::CounterChange,
        EventPayload::Discard { .. } => TriggerTiming::Discard,
        EventPayload::HandReveal { .. } => TriggerTiming::HandReveal,
        EventPayload::Banish { .. } => TriggerTiming::Banish,
        EventPayload::Draw { .. } => TriggerTiming::Draw,
        EventPayload::DeckSearched { .. } => TriggerTiming::DeckSearched,
        EventPayload::DriveGained { .. } => TriggerTiming::DriveGained,
        EventPayload::DriveChecked { .. } => TriggerTiming::DriveChecked,
        EventPayload::DriveTrigger { .. } => TriggerTiming::DriveTrigger,
        EventPayload::Dice { .. } => TriggerTiming::Dice,
        EventPayload::LimitBreak { event } if event.final_break => TriggerTiming::FinalLimitBreak,
        EventPayload::LimitBreak { .. } => TriggerTiming::LimitBreak,
        EventPayload::Equip { .. } => TriggerTiming::Equip,
        EventPayload::Move { .. } => TriggerTiming::Move,
        EventPayload::Race { .. } => TriggerTiming::Race,
        EventPayload::LifeChange { .. } => TriggerTiming::LifeChange,
        EventPayload::Damage { .. } => TriggerTiming::Damage,
    }
}

impl Game {
    /// Physical holder behind a current pending-order option; the trusted exam runner
    /// resolves fixture labels with it after the holder stops being identifiable.
    #[cfg(feature = "runner")]
    pub(crate) fn referee_pending_holder(&self, handle: u64) -> Option<&str> {
        let (view, ids) = self.card_runtime.control.question.as_ref()?;
        let InputDomain::Pending(options) = &view.domain else {
            return None;
        };
        let (_, id) = options
            .iter()
            .zip(ids)
            .find(|(option, _)| option.handle == handle)?;
        self.card_runtime
            .control
            .pending
            .iter()
            .find(|pending| pending.id == *id)
            .map(|pending| pending.holder.as_str())
    }

    pub(in crate::game::internal) fn player_pending_options(
        &self,
        actor: Viewer,
        options: &[PendingOption],
        ids: &[u64],
    ) -> Result<Vec<PendingChoice>> {
        if options.len() != ids.len() {
            return Err(invalid("inconsistent pending coordinates"));
        }
        options
            .iter()
            .zip(ids)
            .map(|(option, id)| {
                let occurrence = self
                    .card_runtime
                    .control
                    .pending
                    .iter()
                    .find(|pending| pending.id == *id)
                    .ok_or_else(|| invalid("missing frozen pending occurrence"))?;
                Ok(occurrence.player_option(self, actor, option))
            })
            .collect()
    }
}
