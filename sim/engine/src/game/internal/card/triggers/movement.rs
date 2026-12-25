//! Movement observers separate the event subject from their live or departed source information.
use super::{
    Ability, AbilityKind, AbilityOrigin, Cause, EventHeader, EventPattern, EventPayload,
    EventSnapshotPolicy, Frame, Game, LeaveFieldEvent, LimitSpec, Object, PendingOccurrence,
    PendingSource, Result, RuntimeZoneRef, SnapshotId, SourceInformation, TriggerAggregation,
    TriggerCondition, ZoneKind, invalid, optional_payment, player_id, unsupported,
};
use crate::game::Zone;
use crate::game::internal::admission::PlannedAbility;
use crate::game::internal::conditions::subject as subject_condition;
use crate::game::internal::grant::EffectiveAbility;
use crate::game::movement::MovementDestinations;
use crate::game::object_table::ObjectSnapshot;
use crate::ir::events::subject::{SubjectFields, SubjectFilter, SubjectInformation};
use crate::ir::events::zone_gate::{DepartureGate, ZoneCountGate};
use crate::ir::history_turn::source_link::SourceLink;
use crate::ir::{DestroyEvent, EnterExEvent, EntryOrigin, KeywordId, PlayerId};

pub(in crate::game) struct DepartingExObserver {
    holder: String,
    ability: EffectiveAbility,
    source: PendingSource,
}

pub(super) fn filter(ability: &Ability) -> Option<SubjectFilter> {
    if !matches!(ability.source.origin, AbilityOrigin::Printed { .. }) {
        return None;
    }
    let TriggerCondition::Event { pattern } = &ability.trigger.as_ref()?.on else {
        return None;
    };
    match pattern {
        EventPattern::LeaveField { binding, predicate } => SourceLink::parse(*binding, predicate)
            .map(|link| link.subject)
            .or_else(|| DepartureGate::parse(*binding, predicate).map(|(gate, _)| gate.subject))
            .or_else(|| SubjectFilter::parse(SubjectFields::Cemetery(*binding), predicate))
            .or_else(|| SubjectFilter::parse(SubjectFields::Hand(*binding), predicate))
            .or_else(|| SubjectFilter::parse(SubjectFields::Leave(*binding), predicate)),
        EventPattern::Destroy { binding, predicate } => {
            SubjectFilter::parse(SubjectFields::Destroy(*binding), predicate)
        }
        EventPattern::EnterEx { binding, predicate } => {
            SubjectFilter::parse(SubjectFields::Ex(*binding), predicate)
        }
        _ => None,
    }
}

fn destination_matches(on: &TriggerCondition, destination: &str) -> bool {
    let TriggerCondition::Event {
        pattern: EventPattern::LeaveField { binding, predicate },
    } = on
    else {
        return true;
    };
    if SourceLink::parse(*binding, predicate).is_some() {
        return destination == "cemetery";
    }
    if let Some((_, fields)) = DepartureGate::parse(*binding, predicate) {
        return match fields {
            SubjectFields::Cemetery(_) => destination == "cemetery",
            SubjectFields::Hand(_) => destination == "hand",
            _ => true,
        };
    }
    [
        (SubjectFields::Cemetery(*binding), "cemetery"),
        (SubjectFields::Hand(*binding), "hand"),
    ]
    .into_iter()
    .all(|(fields, expected)| {
        SubjectFilter::parse(fields, predicate).is_none() || destination == expected
    })
}

/// 「EXエリアにこれが置かれたとき」 is active in EX and observes only its own arrival there.
pub(in crate::game::internal) fn ex_self_entry(ability: &Ability) -> bool {
    ability.active_zones == [ZoneKind::Ex]
        && matches!(
            ability.trigger.as_ref().map(|trigger| &trigger.on),
            Some(TriggerCondition::Event {
                pattern: EventPattern::EnterEx { .. }
            })
        )
        && filter(ability).is_some_and(|plan| plan.itself == Some(true))
}

pub(super) fn check_header(ability: &Ability) -> Result<bool> {
    let Some(plan) = filter(ability) else {
        return Ok(false);
    };
    // 「これと同名を除く」 is admitted for history queries only; observers never capture the
    // holder's names, so such a header would fail on the first matching departure.
    if plan.not_same_name {
        return Err(unsupported("movement observer holder name exclusion"));
    }
    let trigger = ability
        .trigger
        .as_ref()
        .ok_or_else(|| invalid("missing movement trigger"))?;
    if ability.kind != AbilityKind::Triggered
        || !optional_payment::trigger_play(ability)
        || (trigger.active_zones != [ZoneKind::Field]
            && !(trigger.active_zones == [ZoneKind::Ex] && ex_self_entry(ability)))
        || trigger.view
            != if matches!(
                trigger.on,
                TriggerCondition::Event {
                    pattern: EventPattern::LeaveField { .. } | EventPattern::Destroy { .. }
                }
            ) {
                EventSnapshotPolicy::BeforeExit
            } else {
                EventSnapshotPolicy::AfterEntry
            }
        || trigger.aggregation != (TriggerAggregation::PerFact {})
        || trigger
            .limit
            .is_some_and(|limit| !LimitSpec::is_triggered(limit))
    {
        return Err(unsupported("printed per-fact movement header"));
    }
    Ok(true)
}

/// Whether a definition observes departures (`exit`) or EX arrivals.
pub(in crate::game::internal) fn observer(ability: &PlannedAbility, exit: bool) -> bool {
    matches!(
        ability.node.trigger.as_ref().map(|trigger| &trigger.on),
        Some(TriggerCondition::Event {
            pattern: EventPattern::LeaveField { .. } | EventPattern::Destroy { .. }
        })
    ) == exit
        && ability.movement_filter().is_some()
}

fn origin(previous: &Object) -> Result<EntryOrigin> {
    Ok(match previous.zone.as_str() {
        "void" => EntryOrigin::Other {},
        "ex" => EntryOrigin::Zone { zone: ZoneKind::Ex },
        "field" => EntryOrigin::Zone {
            zone: ZoneKind::Field,
        },
        "hand" => EntryOrigin::Zone {
            zone: ZoneKind::Hand,
        },
        "deck" => EntryOrigin::Zone {
            zone: ZoneKind::Deck,
        },
        "cemetery" => EntryOrigin::Zone {
            zone: ZoneKind::Cemetery,
        },
        "banish" => EntryOrigin::Zone {
            zone: ZoneKind::Banish,
        },
        "evolve_deck" => EntryOrigin::Zone {
            zone: ZoneKind::Evolve,
        },
        _ => return Err(unsupported("EX entry origin")),
    })
}

impl Game {
    pub(super) fn movement_header(
        &mut self,
        id: &str,
        before: SnapshotId,
        frame: &Frame,
        active: PlayerId,
    ) -> Result<EventHeader> {
        let cause = self.departure_cause(id, frame)?;
        let source = self.card_runtime.control.active_source;
        self.pending_header(
            source.map_or(active, |source| source.controller),
            cause,
            if matches!(cause, Cause::Rule { .. }) {
                None
            } else {
                source
            },
            before,
        )
    }

    /// Every observer of one batch reads the zone before any member moves (Q2590, Q2620).
    fn zone_count_gate(&self, gate: ZoneCountGate, observer: PlayerId) -> Result<bool> {
        let player = if gate.own {
            observer
        } else {
            PlayerId {
                seat: if observer.seat == 1 { 2 } else { 1 },
            }
        };
        let zone = match gate.zone {
            ZoneKind::Cemetery => "cemetery",
            ZoneKind::Field => "field",
            ZoneKind::Ex => "ex",
            _ => return Err(unsupported("departure zone gate")),
        };
        // Fillers stand for that many cards, as every other zone count reads them.
        let count = u64::try_from(self.zone_count(super::super::seat_name(player)?, zone))
            .map_err(|_negative| invalid("zone count"))?;
        Ok(gate.admits(count))
    }

    fn has_movement_observers(&self, exit: bool) -> bool {
        self.card_runtime
            .definitions
            .cards
            .values()
            .any(|program| program.observes_movement(exit))
    }

    fn movement_observers(&self, exit: bool) -> Result<Vec<(String, Vec<PlannedAbility>)>> {
        if !self.has_movement_observers(exit) {
            return Ok(Vec::new());
        }
        self.field_ids()
            .into_iter()
            .map(|id| {
                let abilities = self
                    .internal_printed_abilities(&id)?
                    .iter()
                    .filter(|ability| {
                        observer(ability, exit) && ability.node.active_zones == [ZoneKind::Field]
                    })
                    .cloned()
                    .collect();
                Ok((id, abilities))
            })
            .collect()
    }

    fn ex_observers(&self) -> Result<Vec<(String, Vec<EffectiveAbility>)>> {
        let mut observers = self
            .movement_observers(false)?
            .into_iter()
            .map(|(holder, abilities)| {
                (
                    holder,
                    abilities.into_iter().map(EffectiveAbility::from).collect(),
                )
            })
            .collect::<Vec<_>>();
        if self.internal_has_granted_definitions() {
            for holder in self.field_ids() {
                let granted = self
                    .internal_effective_abilities(&holder)?
                    .iter()
                    .filter(|ability| {
                        ability.grant.is_some()
                            && ability.node.active_zones == [ZoneKind::Field]
                            && observer(ability, false)
                    })
                    .cloned()
                    .collect::<Vec<_>>();
                if !granted.is_empty() {
                    observers.push((holder, granted));
                }
            }
        }
        Ok(observers)
    }

    pub(in crate::game) fn internal_before_ex_entries(
        &mut self,
        requested_zone: &str,
        leaving: &[ObjectSnapshot],
        destinations: &MovementDestinations<'_>,
        before: SnapshotId,
    ) -> Result<Vec<DepartingExObserver>> {
        if requested_zone != "ex"
            || leaving.is_empty()
            || self.card_runtime.is_empty()
            || (!self.internal_has_granted_definitions() && !self.has_movement_observers(false))
        {
            return Ok(Vec::new());
        }
        let mut observers = Vec::new();
        for object in leaving {
            let holder = &object.id;
            if destinations
                .get(holder)
                .is_none_or(|zone| *zone == Zone::Field)
            {
                continue;
            }
            for ability in &self.internal_effective_abilities(holder)? {
                if ability.node.active_zones != [ZoneKind::Field] || !observer(ability, false) {
                    continue;
                }
                // CR 10.7.4.2 keeps the instance that was active before the batch moved it.
                let reference = self.internal_effective_source(holder, ability)?;
                let mut information = SourceInformation::current(self, reference)?;
                information.seal(Some(
                    self.information_snapshot(reference.holder)?.at(before),
                ));
                let mut source = self.pending_source(holder, reference, information)?;
                if let Some(grant) = &ability.grant {
                    source.card.clone_from(&grant.provider().card);
                }
                observers.push(DepartingExObserver {
                    holder: holder.clone(),
                    ability: ability.clone(),
                    source,
                });
            }
        }
        Ok(observers)
    }

    fn departure_destination(
        previous: &Object,
        destination: &str,
        side: Option<&str>,
        frame: &Frame,
    ) -> Result<RuntimeZoneRef> {
        let kind = match destination {
            "cemetery" => ZoneKind::Cemetery,
            "hand" => ZoneKind::Hand,
            "deck" => ZoneKind::Deck,
            "banish" => ZoneKind::Banish,
            "ex" => ZoneKind::Ex,
            "evolve_deck" => ZoneKind::Evolve,
            _ => return Err(unsupported("departure destination")),
        };
        let zone = Zone::parse(destination).ok_or_else(|| invalid("unknown movement zone"))?;
        let to_player = player_id(Self::placement_controller(previous, zone, side, frame)?.name())?;
        Ok(RuntimeZoneRef {
            player: to_player,
            kind,
        })
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Departure observers share one atomic movement transaction."
    )]
    pub(super) fn movement_departures(
        &mut self,
        id: &str,
        destinations: &MovementDestinations<'_>,
        before: SnapshotId,
        side: Option<&str>,
        frame: &Frame,
    ) -> Result<Vec<PendingOccurrence>> {
        let previous = self.object(id)?.clone();
        let Some(destination) = destinations.get(id).copied().map(Zone::name) else {
            return Ok(Vec::new());
        };
        if previous.zone != "field" || destination == "field" {
            return Ok(Vec::new());
        }
        let observers = self.movement_observers(true)?;
        if observers.iter().all(|(_, abilities)| abilities.is_empty()) {
            return Ok(Vec::new());
        }
        let keyword_filter = observers.iter().any(|(_, abilities)| {
            abilities.iter().any(|ability| {
                ability
                    .movement_filter()
                    .is_some_and(|plan| plan.keyword.is_some())
            })
        });
        // All batch members and their grant providers still exist in this pre-exit state.
        let keywords: &[KeywordId] = if keyword_filter && self.keywords(id)?.contains("guard") {
            &[KeywordId::Ward]
        } else {
            &[]
        };
        let object = self.internal_current_reference(id)?;
        let snapshot = self.information_snapshot(object)?.at(before);
        let lki = snapshot.view();
        let characters = self.internal_characteristics(id)?;
        let controller = player_id(&previous.controller)?;
        let token = self.object_type(id)?.contains("トークン");
        let active = player_id(self.active())?;
        let mut candidates = Vec::new();
        let mut shared_header: Option<EventHeader> = None;
        for (holder, abilities) in observers {
            let actor = player_id(&self.object(&holder)?.controller)?;
            for ability in abilities {
                let on = &ability
                    .node
                    .trigger
                    .as_ref()
                    .ok_or_else(|| invalid("missing departure trigger"))?
                    .on;
                let destroyed = matches!(
                    on,
                    TriggerCondition::Event {
                        pattern: EventPattern::Destroy { .. }
                    }
                );
                let marked_destroyed = frame
                    .values
                    .get("destroyed_subjects")
                    .and_then(serde_json::Value::as_array)
                    .is_some_and(|ids| ids.iter().any(|value| value.as_str() == Some(id)));
                if destroyed && (destination != "cemetery" || !marked_destroyed) {
                    continue;
                }
                if !destination_matches(on, destination) {
                    continue;
                }
                let plan = ability
                    .movement_filter()
                    .ok_or_else(|| invalid("missing movement filter"))?;
                if !subject_condition::matches(
                    plan,
                    &SubjectInformation {
                        keywords,
                        original_cost: Some(snapshot.original_cost()),
                        effective_cost: None,
                        kind: Some(characters.kind),
                        traits: &characters.traits,
                        names: &characters.names,
                        class: characters.class.as_ref(),
                    },
                    holder == id,
                    actor,
                    controller,
                    active,
                    token,
                )? {
                    continue;
                }
                if let TriggerCondition::Event {
                    pattern: EventPattern::LeaveField { binding, predicate },
                } = on
                    && let Some(link) = SourceLink::parse(*binding, predicate)
                {
                    let holder_reference = self.internal_current_reference(&holder)?;
                    if !self.internal_damage_source_link(object, holder_reference, actor, &link) {
                        continue;
                    }
                }
                if let TriggerCondition::Event {
                    pattern: EventPattern::LeaveField { binding, predicate },
                } = on
                    && let Some((gate, _)) = DepartureGate::parse(*binding, predicate)
                    && !self.zone_count_gate(gate.gate, actor)?
                {
                    continue;
                }
                let source = self.internal_card_source(&holder, ability.node.id, actor)?;
                let mut information = SourceInformation::current(self, source)?;
                if destinations
                    .get(&holder)
                    .is_some_and(|zone| *zone != Zone::Field)
                {
                    information.seal(Some(self.information_snapshot(source.holder)?.at(before)));
                }
                let header = if let Some(header) = &shared_header {
                    header.clone()
                } else {
                    let generated = self.movement_header(id, before, frame, active)?;
                    shared_header = Some(generated.clone());
                    generated
                };
                let leave = LeaveFieldEvent {
                    object_before: object,
                    controller,
                    lki,
                    to: Self::departure_destination(&previous, destination, side, frame)?,
                };
                let mut pending = self.new_pending(
                    &holder,
                    source,
                    ability,
                    information,
                    header,
                    if destroyed { None } else { Some(leave) },
                )?;
                if destroyed {
                    pending.timing = Some(EventPayload::Destroy {
                        event: DestroyEvent {
                            object_before: object,
                            characters: characters.clone(),
                            controller,
                        },
                    });
                }
                candidates.push(pending);
            }
        }
        Ok(candidates)
    }

    pub(in crate::game) fn internal_ex_events(
        &mut self,
        previous: &[&Object],
        departed: &[DepartingExObserver],
        before: SnapshotId,
        frame: &Frame,
    ) -> Result<()> {
        if previous.is_empty() {
            return Ok(());
        }
        let mut observers = self.ex_observers()?;
        // An arriving card's own EX-zone ability sees the move that activates it (CR 10.7.4.2).
        for old in previous {
            let own = self
                .internal_printed_abilities(&old.id)?
                .iter()
                .filter(|ability| ex_self_entry(&ability.node))
                .cloned()
                .map(EffectiveAbility::from)
                .collect::<Vec<_>>();
            if !own.is_empty() {
                observers.push((old.id.clone(), own));
            }
        }
        if departed.is_empty() && observers.iter().all(|(_, abilities)| abilities.is_empty()) {
            return Ok(());
        }
        let current = observers.iter().flat_map(|(holder, abilities)| {
            abilities.iter().map(move |ability| (holder, ability, None))
        });
        let departed = departed
            .iter()
            .map(|entry| (&entry.holder, &entry.ability, Some(&entry.source)));
        let active = player_id(self.active())?;
        let mut candidates = Vec::new();
        for old in previous {
            let object = self.internal_current_reference(&old.id)?;
            if object.generation.0
                != old
                    .generation
                    .checked_add(1)
                    .ok_or_else(|| invalid("EX generation overflow"))?
            {
                return Err(invalid("EX entry did not commit"));
            }
            let controller = player_id(&self.object(&old.id)?.controller)?;
            let characters = self.internal_characteristics(&old.id)?;
            let mut shared_header: Option<EventHeader> = None;
            for (holder, ability, source) in current.clone().chain(departed.clone()) {
                let actor = match source {
                    Some(source) => source.reference.controller,
                    None => player_id(&self.object(holder)?.controller)?,
                };
                let plan = ability
                    .movement_filter()
                    .ok_or_else(|| invalid("missing EX filter"))?;
                if !subject_condition::matches(
                    plan,
                    &SubjectInformation::from_characters(&characters, None),
                    *holder == old.id,
                    actor,
                    controller,
                    active,
                    false,
                )? {
                    continue;
                }
                let header = if let Some(header) = &shared_header {
                    header.clone()
                } else {
                    let generated = self.movement_header(&old.id, before, frame, active)?;
                    shared_header = Some(generated.clone());
                    generated
                };
                let event = EventPayload::EnterEx {
                    event: EnterExEvent {
                        object,
                        from: origin(old)?,
                        controller,
                        characters: characters.clone(),
                    },
                };
                let pending = if let Some(source) = source {
                    let mut pending = self.pending_from_source(
                        holder,
                        source.clone(),
                        ability.definition.clone(),
                        header,
                        None,
                    )?;
                    pending.timing = Some(event);
                    pending.capture_subject_information(self)?;
                    pending.capture_history(self)?;
                    pending
                } else {
                    self.timing_occurrence(holder, ability.clone(), &header, event)?
                };
                candidates.push(pending);
            }
        }
        self.internal_admit_pending(candidates)
    }
}

#[cfg(test)]
mod tests;
