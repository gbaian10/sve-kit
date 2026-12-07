//! Completed rule actions produce immutable contexts before Quick or end-phase progression.
use super::{
    Ability, AbilityKind, AbilityOrigin, Cause, EventHeader, EventPattern, EventSnapshotPolicy,
    Game, KeywordId, PendingOccurrence, Phase, Result, SnapshotId, SourceInformation,
    TriggerAggregation, TriggerCondition, TurnId, ZoneKind, invalid, player_id, unsupported,
};
use crate::game::EventCause;
use crate::game::Frame;
use crate::game::damage::damage_flags;
use crate::game::internal::admission::AdmittedCard;
use crate::game::internal::conditions::subject as subject_condition;
use crate::game::internal::grant;
use crate::game::internal::source::SourceSnapshot;
use crate::game::internal::{DamageOccurrence, SubjectHistoryEvent};
use crate::game::object_state::ObjectNumber;
use crate::game::object_table::{Locate, ObjectSlot};
#[cfg(feature = "runner")]
use crate::game::{Numbering, Step};
use crate::game::{int, string};
use crate::ir::dice as ir_dice;
use crate::ir::events::damage::DamageFilter;
use crate::ir::events::fusion;
use crate::ir::events::subscriptions;
use crate::ir::optional_payment;
use crate::ir::{
    AttackEvent, Edge, EventPayload as Event, Generation, Nat, ObjectRef, PhaseEvent, PlayerId,
    PlayerRef, RuntimeDamageRecipient,
};
use crate::ir::{BatchPolicy, LimitSpec, TriggerSpec};
use crate::ir::{DamageEvent, DamageFlags, PositiveInt, RuntimeObjectView};
use crate::ir::{EntryOrigin, Expr, ObjectFrozen, Predicate};
use core::num::NonZeroU64;
use serde_json::Value;

use crate::ir::events::timing::{
    attack_predicate, evolve_predicate, opponent, phase_predicate, second_header, targeted_filter,
};

use crate::game::internal::grant::EffectiveAbility;

pub(super) fn check_header(ability: &Ability) -> Result<bool> {
    let Some(trigger) = &ability.trigger else {
        return Ok(false);
    };
    if fusion::has_phase(ability) {
        return super::fusion::check_header(ability);
    }
    let admitted = if observes_printed_event(ability) {
        true
    } else if let Some(valid) = second_header(ability) {
        valid
    } else {
        match (&ability.source.origin, &trigger.on) {
            (
                AbilityOrigin::Keyword {
                    keyword: KeywordId::OnDriveGain,
                    origin,
                },
                TriggerCondition::Event {
                    pattern: EventPattern::DriveGained { binding, predicate },
                },
            ) => {
                matches!(origin.as_ref(), AbilityOrigin::Printed { .. })
                    && *predicate
                        == Expr::Compute(Box::new(Predicate::ObjectEquals {
                            left: Expr::Frozen(Box::new(ObjectFrozen::DriveGainedSubject {
                                event: *binding,
                            })),
                            right: Expr::Frozen(Box::new(ObjectFrozen::SourceHolder {})),
                        }))
            }
            (
                AbilityOrigin::Keyword {
                    keyword: KeywordId::OnRace,
                    origin,
                },
                TriggerCondition::Event {
                    pattern: EventPattern::Race { binding, predicate },
                },
            ) => {
                matches!(origin.as_ref(), AbilityOrigin::Printed { .. })
                    && *predicate
                        == Expr::Compute(Box::new(Predicate::ObjectEquals {
                            left: Expr::Frozen(Box::new(ObjectFrozen::RaceSubject {
                                event: *binding,
                            })),
                            right: Expr::Frozen(Box::new(ObjectFrozen::SourceHolder {})),
                        }))
            }
            (
                AbilityOrigin::Keyword {
                    keyword: KeywordId::OnAttack,
                    origin,
                },
                TriggerCondition::Event {
                    pattern: EventPattern::Attack { binding, predicate },
                },
            ) => {
                matches!(origin.as_ref(), AbilityOrigin::Printed { .. })
                    && *predicate == attack_predicate(*binding)
            }
            (
                AbilityOrigin::Keyword {
                    keyword: KeywordId::OnEvolve,
                    origin,
                },
                TriggerCondition::Event {
                    pattern: EventPattern::Evolve { binding, predicate },
                },
            ) => {
                matches!(origin.as_ref(), AbilityOrigin::Printed { .. })
                    && *predicate == evolve_predicate(*binding)
            }
            _ => return Ok(false),
        }
    };
    if !admitted
        || ability.kind != AbilityKind::Triggered
        || !optional_payment::trigger_play(ability)
        || !timing_zone_allowed(ability, trigger)
        || trigger.view
            != if matches!(
                trigger.on,
                TriggerCondition::Event {
                    pattern: EventPattern::LeaveField { .. }
                }
            ) {
                EventSnapshotPolicy::BeforeExit
            } else {
                EventSnapshotPolicy::AfterEntry
            }
        || trigger
            .limit
            .is_some_and(|limit| !LimitSpec::is_triggered(limit))
        || !aggregation_allowed(trigger)
    {
        return Err(unsupported(
            "printed timing aggregation or self-event header",
        ));
    }
    Ok(true)
}

fn observes_printed_event(ability: &Ability) -> bool {
    super::evolution::observer_filter(ability).is_some() || targeted_filter(ability).is_some()
}

fn timing_zone_allowed(ability: &Ability, trigger: &TriggerSpec) -> bool {
    trigger.active_zones == [ZoneKind::Field]
        || super::phase_in_zone(ability, ZoneKind::Ex)
        || (super::phase_in_zone(ability, ZoneKind::Cemetery)
            && super::played::cemetery_body(ability))
        || super::evolution::ex_evolution(ability)
}

fn aggregation_allowed(trigger: &TriggerSpec) -> bool {
    if let TriggerCondition::Event {
        pattern: EventPattern::Damage { binding, predicate },
    } = &trigger.on
        && let Some(plan) = DamageFilter::parse(*binding, predicate)
        && plan.requires_instruction_batch()
    {
        plan.instruction_batch()
            && trigger.aggregation
                == (TriggerAggregation::PerBatch {
                    key: BatchPolicy::Instruction {},
                })
    } else {
        trigger.aggregation == (TriggerAggregation::PerFact {})
    }
}

pub(super) fn public_event(event: &Event, position: u64) -> Result<String> {
    match event {
        Event::DriveGained { .. } => Ok(format!("DriveGained at field slot {position}")),
        Event::Race { event } => Ok(format!("Race {} at field slot {position}", event.ordinal.0)),
        Event::EnterField { event } => {
            let origin = match event.from {
                EntryOrigin::Zone { zone } => format!("from {zone:?}"),
                EntryOrigin::Other {} => "by creation".into(),
            };
            Ok(format!(
                "EnterField {:?} {origin} at field slot {position}",
                event.characters.names
            ))
        }
        // The source may be a field observer or the arriving EX card itself.
        Event::EnterEx { .. } => Ok(format!("EnterEx while source at slot {position}")),
        Event::StatChange { .. } => Ok(format!("StatChange at field slot {position}")),
        Event::Posture { event } => Ok(format!(
            "Posture {:?} at field slot {position}",
            event.after
        )),
        Event::Destroy { .. } => Ok(format!("Destroy while source at field slot {position}")),
        Event::UbActivated { .. } => {
            Ok(format!("UbActivated while source at field slot {position}"))
        }
        Event::Fused { .. } => Ok(format!("Fused while source at slot {position}")),
        Event::Play { .. } => Ok(format!("Play while source at slot {position}")),
        Event::Discard { .. } => Ok("Discard".into()),
        Event::HandReveal { .. } => Ok("HandReveal".into()),
        Event::Banish { .. } => Ok("Banish".into()),
        Event::Draw { .. } => Ok("Draw".into()),
        Event::DeckSearched { .. } => Ok("DeckSearched".into()),
        Event::DriveChecked { .. } => Ok("DriveChecked".into()),
        Event::DriveTrigger { .. } => Ok("DriveTrigger".into()),
        Event::Dice { event } => Ok(format!("Dice {}", ir_dice::value(event.value))),
        Event::Equip { .. } => Ok(format!("Equip while source at equipment slot {position}")),
        Event::LimitBreak { event } if event.final_break => {
            Ok(format!("FinalLimitBreak at field slot {position}"))
        }
        Event::LimitBreak { .. } => Ok(format!("LimitBreak at field slot {position}")),
        Event::Move { event } => Ok(format!(
            "Move deck to cemetery of player {} at field slot {position}",
            event.from.player.seat
        )),
        Event::Targeted { .. } => Ok(format!("Targeted at field slot {position}")),
        Event::Attack { event } => Ok(format!(
            "Attack {} from field slot {position}",
            event.ordinal.0
        )),
        Event::Phase { event } => Ok(format!(
            "{:?} Begin turn {} player {}",
            event.phase, event.turn.0, event.player.seat
        )),
        Event::Evolve { event } => Ok(format!(
            "Evolve {:?} from field slot {position}",
            event.kind
        )),
        Event::LifeChange { event } => Ok(format!(
            "LifeChange {} player {} at field slot {position}",
            event.delta.0, event.subject.seat
        )),
        Event::Damage { event } => Ok(format!(
            "Damage {} at field slot {position}",
            event.amount.0.get()
        )),
        _ => Err(invalid("unadmitted pending rule event")),
    }
}

impl Game {
    /// Apply an admitted rule action with loaded internal cards, stopping before pending abilities.
    ///
    /// # Errors
    /// Rejects a busy authority, prototype card plays, or an unsupported intervention atomically.
    // Test and runner driver only: players and hosts submit through the player interface.
    #[cfg(feature = "runner")]
    pub fn internal_rule_action(&mut self, decision: &Value) -> Result<Step> {
        if !matches!(
            string(&decision["do"]),
            "evolve"
                | "attack"
                | "end-phase"
                | "guard-act"
                | "end-discard"
                | "choose-start-amulet"
                | "choose-first"
                | "mulligan"
        ) {
            return Err(unsupported("internal rule action or timing"));
        }
        self.check_internal_rule_input()?;
        let node = format!("internal-rule-{}", self.state.next_decision);
        let result = self.apply_rule_decision(decision, &node)?;
        self.state.advance(Numbering::Decision);
        Ok(result)
    }

    pub(in crate::game) fn check_internal_rule_input(&self) -> Result<()> {
        if self.typed.is_some()
            || self.card_runtime.control.checkpoint.is_some()
            || self.card_runtime.has_pending()
            || self.card_runtime.control.question.is_some()
            || self.card_runtime.control.quick.is_some()
            || !self.prepared.is_empty()
        {
            return Err(unsupported("internal rule action or timing"));
        }
        self.check_internal_fixture()?;
        self.check_internal_resources()
    }

    fn timing_abilities(&self, holder: impl Locate) -> Result<Vec<EffectiveAbility>> {
        Ok(self
            .internal_effective_abilities(holder)?
            .iter()
            .filter(|a| is_timing(&a.node))
            .cloned()
            .collect())
    }

    pub(super) fn timing_occurrence(
        &mut self,
        holder: &str,
        ability: impl Into<EffectiveAbility>,
        header: &EventHeader,
        event: Event,
    ) -> Result<PendingOccurrence> {
        let ability = ability.into();
        let source = self.internal_effective_source(holder, &ability)?;
        let provider = ability
            .grant
            .as_ref()
            .map(|origin| origin.provider().card.clone());
        let information = SourceInformation::current(self, source)?;
        let mut pending = self.new_pending(
            holder,
            source,
            ability.definition,
            information,
            header.clone(),
            None,
        )?;
        if let Some(provider) = provider {
            pending.card = provider;
        }
        pending.timing = Some(event);
        pending.capture_subject_information(self)?;
        pending.capture_history(self)?;
        Ok(pending)
    }

    pub(in crate::game) fn internal_attack_event(
        &mut self,
        attacker: &str,
        target: &str,
        before: SnapshotId,
    ) -> Result<()> {
        use crate::ir::events::attack::filter;
        self.internal_record_subject_event(attacker, SubjectHistoryEvent::Attack)?;
        if !self.internal_has_granted_definitions()
            && !self.card_runtime.definitions.cards.values().any(|program| {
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
        {
            return Ok(());
        }
        let actor = player_id(&self.object(attacker)?.controller)?;
        let active = player_id(self.active())?;
        let observers = self.attack_observers(attacker, actor, active)?;
        if observers.is_empty() {
            return Ok(());
        }
        let target = if let Some(seat) = target.strip_suffix(".leader") {
            RuntimeDamageRecipient::Leader {
                player: player_id(seat)?,
            }
        } else {
            self.internal_object_reference(target, self.object(target)?.generation)?
        };
        let event = AttackEvent {
            attacker: self.internal_current_reference(attacker)?,
            target,
            controller: actor,
            ordinal: Nat(u64::try_from(
                self.object(attacker)?
                    .state
                    .number_or_zero(ObjectNumber::AttacksThisTurn),
            )
            .map_err(invalid)?),
        };
        let header =
            self.pending_header(actor, Cause::PlayerAction { player: actor }, None, before)?;
        let mut pending = Vec::new();
        for (holder, ability) in observers {
            pending.push(self.timing_occurrence(
                &holder,
                ability,
                &header,
                Event::Attack { event },
            )?);
        }
        self.internal_admit_pending(pending)
    }

    fn attack_observers(
        &self,
        attacker: &str,
        actor: PlayerId,
        active: PlayerId,
    ) -> Result<Vec<(String, EffectiveAbility)>> {
        use crate::ir::Stat;
        use crate::ir::events::attack::filter;
        let mut observers = Vec::new();
        let information = self.event_subject_information(attacker)?;
        let mut keywords = None;
        let mut power = None;
        for holder in self.field_ids() {
            let slot = self.locate(&holder)?;
            self.require_internal_abilities(slot, "field attack observer")?;
            let controller = player_id(&self.object(slot)?.controller)?;
            for ability in self.timing_abilities(slot)? {
                let Some(plan) = filter(&ability.node) else {
                    continue;
                };
                if ability.node.active_zones != [ZoneKind::Field]
                    || plan
                        .own_turn
                        .is_some_and(|own| own != (controller == active))
                {
                    continue;
                }
                if !subject_condition::matches(
                    &plan.subject,
                    &information.borrowed(),
                    holder == attacker,
                    controller,
                    actor,
                    active,
                    information.token,
                )? {
                    continue;
                }
                if !plan.keywords_any.is_empty() {
                    if keywords.is_none() {
                        keywords = Some(self.keywords(attacker)?);
                    }
                    let actual = keywords
                        .as_ref()
                        .ok_or_else(|| invalid("missing attack keywords"))?;
                    if !plan.keywords_any.iter().any(|keyword| {
                        (match keyword {
                            KeywordId::SingleDrive => Some("single_drive"),
                            KeywordId::TwinDrive => Some("twin_drive"),
                            _ => grant::keyword(*keyword),
                        })
                        .is_some_and(|name| actual.contains(name))
                    }) {
                        continue;
                    }
                }
                if let Some(minimum) = plan.power_at_least {
                    let actual = if let Some(power) = power {
                        power
                    } else {
                        let actual = self.internal_numeric_stat(attacker, Stat::Attack)?;
                        power = Some(actual);
                        actual
                    };
                    if actual < minimum.0 {
                        continue;
                    }
                }
                observers.push((holder.clone(), ability));
            }
        }
        Ok(observers)
    }

    fn combat_damage_event(&mut self, hit: &Value, before: SnapshotId) -> Result<DamageEvent> {
        let source = string(&hit["source"]);
        let recipient = if let Some(seat) = string(&hit["target"]).strip_suffix(".leader") {
            RuntimeDamageRecipient::Leader {
                player: player_id(seat)?,
            }
        } else {
            RuntimeDamageRecipient::Object {
                object: self.internal_current_reference(string(&hit["target"]))?,
            }
        };
        Ok(DamageEvent {
            source: RuntimeObjectView {
                object: self.internal_current_reference(source)?,
                snapshot: before,
            },
            recipient,
            amount: PositiveInt(
                NonZeroU64::new(u64::try_from(int(&hit["amount"])).map_err(invalid)?)
                    .ok_or_else(|| invalid("nonpositive actual damage"))?,
            ),
            flags: damage_flags(hit),
            controller: player_id(&self.object(source)?.controller)?,
        })
    }

    fn no_damage_observers(&self) -> bool {
        !self.card_runtime.definitions.needs_damage_context
            && !self.internal_has_drain_grants()
            && !self.internal_has_granted_definitions()
    }

    pub(in crate::game) fn internal_battle_damage_events(
        &mut self,
        hits: &[Value],
        before: SnapshotId,
    ) -> Result<Vec<DamageEvent>> {
        hits.iter()
            .map(|hit| {
                if hit["battle"] != true {
                    return Err(unsupported("unadmitted damage producer"));
                }
                self.combat_damage_event(hit, before)
            })
            .collect()
    }

    pub(in crate::game) fn internal_combat_damage_occurrences(
        &mut self,
        hits: &[Value],
        before: SnapshotId,
    ) -> Result<Option<Vec<DamageOccurrence>>> {
        if self.no_damage_observers() {
            return Ok(None);
        }
        self.internal_battle_damage_events(hits, before)?
            .into_iter()
            .map(|event| {
                let source = self.information_snapshot(event.source.object)?.at(before);
                Ok(DamageOccurrence { event, source })
            })
            .collect::<Result<Vec<_>>>()
            .map(Some)
    }

    pub(in crate::game) fn internal_damage_events(
        &mut self,
        hits: &[Value],
        facts: Option<&[DamageOccurrence]>,
        frame: &Frame,
        before: SnapshotId,
    ) -> Result<()> {
        if self.no_damage_observers() {
            return Ok(());
        }
        let facts = facts.ok_or_else(|| invalid("missing actual damage occurrences"))?;
        if hits.len() != facts.len() {
            return Err(invalid("damage occurrence count mismatch"));
        }
        let active = player_id(self.active())?;
        let static_grants_possible = !hits.is_empty() && self.may_have_static_grant_providers();
        let mut pending = Vec::new();
        for (hit, damage) in hits.iter().zip(facts) {
            let recipient_id = string(&hit["target"]);
            let event = damage.event;
            if damage.source.view() != event.source {
                return Err(invalid("damage source snapshot mismatch"));
            }
            let committed_recipient = if let Some(seat) = recipient_id.strip_suffix(".leader") {
                RuntimeDamageRecipient::Leader {
                    player: player_id(seat)?,
                }
            } else {
                RuntimeDamageRecipient::Object {
                    object: self.internal_current_reference(recipient_id)?,
                }
            };
            if event.recipient != committed_recipient {
                return Err(invalid("damage recipient proof mismatch"));
            }
            let observers =
                self.damage_observers(hit, event, &damage.source, active, static_grants_possible)?;
            if observers.is_empty() {
                continue;
            }
            let (cause, actor, source) = if event.flags == DamageFlags::Ability {
                let execution = frame
                    .cause
                    .execution()
                    .ok_or_else(|| invalid("missing damage execution cause"))?;
                let source = self.card_runtime.control.active_source;
                (
                    Cause::Effect { execution },
                    source.map_or(event.controller, |source| source.controller),
                    source,
                )
            } else {
                (
                    Cause::Rule {
                        rule: self.rule_id("8.4.9")?,
                    },
                    active,
                    None,
                )
            };
            let header = self.pending_header(actor, cause, source, before)?;
            for (holder, ability) in observers {
                let occurrence = if let Some(origin) = ability
                    .grant
                    .as_ref()
                    .filter(|_| ability.definition.printed_keyword() == Some(KeywordId::Drain))
                {
                    let granted_source = self.internal_granted_drain_source(&holder, origin)?;
                    let information = SourceInformation::current(self, granted_source)?;
                    let mut occurrence = self.new_pending(
                        &holder,
                        granted_source,
                        ability.definition,
                        information,
                        header.clone(),
                        None,
                    )?;
                    occurrence.card.clone_from(&origin.provider().card);
                    occurrence.timing = Some(Event::Damage { event });
                    occurrence
                } else {
                    self.timing_occurrence(&holder, ability, &header, Event::Damage { event })?
                };
                pending.push(occurrence);
            }
        }
        self.internal_admit_pending(pending)
    }

    fn damage_abilities(&self, holder: ObjectSlot) -> Result<Vec<EffectiveAbility>> {
        let printed = self.timing_abilities(holder)?;
        let printed_drain = printed
            .iter()
            .any(|ability| ability.definition.printed_keyword() == Some(KeywordId::Drain));
        let mut abilities = printed;
        // CR 12.13.3 treats printed and granted copies as a single Drain.
        if !printed_drain && let Some(origin) = self.internal_drain_grant(holder)? {
            abilities.push(EffectiveAbility {
                definition: origin.drain_ability()?,
                grant: Some(origin),
            });
        }
        Ok(abilities)
    }

    fn damage_observers(
        &mut self,
        hit: &Value,
        event: DamageEvent,
        information: &SourceSnapshot,
        active: PlayerId,
        static_grants_possible: bool,
    ) -> Result<Vec<(String, EffectiveAbility)>> {
        use crate::ir::events::damage::RecipientFilter;
        let holders = self
            .field_members()
            .filter(|holder| {
                static_grants_possible
                    || self.state.objects.slot(holder).is_none_or(|slot| {
                        self.state.objects.at(slot).is_none_or(|object| {
                            self.admitted_front_without_local_definitions(slot, object)
                                .is_none_or(AdmittedCard::front_observes_damage)
                                || self.installed_drain_grant(slot, object).is_some()
                        })
                    })
            })
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let mut observers = Vec::new();
        for holder in holders {
            let slot = self.locate(&holder)?;
            self.require_internal_abilities(slot, "field damage observer")?;
            let controller = player_id(&self.object(slot)?.controller)?;
            for ability in self.damage_abilities(slot)? {
                let Some(trigger) = &ability.definition.node.trigger else {
                    continue;
                };
                if trigger.active_zones != [ZoneKind::Field] {
                    continue;
                }
                let TriggerCondition::Event {
                    pattern: EventPattern::Damage { binding, predicate },
                } = &trigger.on
                else {
                    continue;
                };
                let Some(plan) = DamageFilter::parse(*binding, predicate) else {
                    continue;
                };
                if (plan.source_field && information.zone != "field")
                    || plan.kind.is_some_and(|kind| !kind.matches(event.flags))
                    || plan
                        .own_turn
                        .is_some_and(|own| own != (controller == active))
                {
                    continue;
                }
                let holder_reference = self.internal_current_reference(&holder)?;
                let recipient_matches = match plan.recipient {
                    None => true,
                    Some(RecipientFilter::SourceHolder) => {
                        event.recipient
                            == (RuntimeDamageRecipient::Object {
                                object: holder_reference,
                            })
                    }
                    Some(RecipientFilter::Leader(own)) => match event.recipient {
                        RuntimeDamageRecipient::Leader { player } => {
                            own.is_none_or(|own| own == (controller == player))
                        }
                        RuntimeDamageRecipient::Object { .. } => false,
                    },
                    Some(RecipientFilter::OpposingFollowers { .. }) => match event.recipient {
                        RuntimeDamageRecipient::Object { .. } => {
                            let recipient = self.object(string(&hit["target"]))?;
                            recipient.zone == "field"
                                && player_id(&recipient.controller)? != controller
                                && self.object_type(&recipient.id)?.contains("フォロワー")
                        }
                        RuntimeDamageRecipient::Leader { .. } => false,
                    },
                };
                if !recipient_matches {
                    continue;
                }
                if let Some(filter) = &plan.dealt {
                    let source_id = string(&hit["source"]);
                    if self
                        .internal_identities()?
                        .get(event.source.object.id)
                        .is_none_or(|id| id != source_id)
                    {
                        return Err(invalid("damage source identity mismatch"));
                    }
                    if !subject_condition::matches(
                        filter,
                        &information.subject.borrowed(),
                        holder_reference == event.source.object,
                        controller,
                        event.controller,
                        active,
                        information.subject.token,
                    )? {
                        continue;
                    }
                }
                observers.push((holder.clone(), ability));
            }
        }
        Ok(observers)
    }

    pub(in crate::game) fn internal_life_change_events(
        &mut self,
        changes: &[(String, i64, i64)],
        cause: &EventCause,
        battle: bool,
        snapshot: SnapshotId,
    ) -> Result<()> {
        use crate::ir::events::life::LifeFilter;
        use crate::ir::{Int, LifeChangeEvent};
        if !self.card_runtime.definitions.cards.values().any(|program| {
            if program
                .card()
                .abilities
                .iter()
                .any(|ability| subscriptions::compound(&ability.node))
            {
                return true;
            }
            program.card().abilities.iter().any(|ability| {
                matches!(
                    ability.node.trigger.as_ref().map(|trigger| &trigger.on),
                    Some(TriggerCondition::Event {
                        pattern: EventPattern::LifeChange { .. }
                    })
                )
            })
        }) && self.card_runtime.delayed.is_empty()
        {
            return Ok(());
        }
        let active = player_id(self.active())?;
        let mut pending = Vec::new();
        for (seat, before, after) in changes {
            let delta = after
                .checked_sub(*before)
                .ok_or_else(|| invalid("life delta overflow"))?;
            if delta == 0 {
                continue;
            }
            let event = LifeChangeEvent {
                subject: player_id(seat)?,
                before: Int(*before),
                after: Int(*after),
                delta: Int(delta),
            };
            let mut observers = Vec::new();
            for holder in self.field_ids() {
                let slot = self.locate(&holder)?;
                self.require_internal_abilities(slot, "field life observer")?;
                let controller = player_id(&self.object(slot)?.controller)?;
                for ability in self.timing_abilities(slot)? {
                    let Some(trigger) = &ability.node.trigger else {
                        continue;
                    };
                    if trigger.active_zones != [ZoneKind::Field] {
                        continue;
                    }
                    let TriggerCondition::Event {
                        pattern: EventPattern::LifeChange { binding, predicate },
                    } = &trigger.on
                    else {
                        continue;
                    };
                    if LifeFilter::parse(*binding, predicate)
                        .is_some_and(|filter| filter.matches(event, controller, active))
                    {
                        observers.push((holder.clone(), ability));
                    }
                }
            }
            if observers.is_empty() && !self.delayed_life_matches(event, active) {
                continue;
            }
            let source = if battle {
                None
            } else {
                self.card_runtime.control.active_source
            };
            let (authority, actor) = if let Some(execution) = cause.execution() {
                (
                    Cause::Effect { execution },
                    source.map_or(event.subject, |source| source.controller),
                )
            } else if battle {
                (
                    Cause::Rule {
                        rule: self.rule_id("8.4.9")?,
                    },
                    active,
                )
            } else {
                return Err(unsupported("unadmitted life change producer"));
            };
            let header = self.pending_header(actor, authority, source, snapshot)?;
            pending.extend(self.delayed_life_pending(event, &header, active)?);
            for (holder, ability) in observers {
                pending.push(self.timing_occurrence(
                    &holder,
                    ability,
                    &header,
                    Event::LifeChange { event },
                )?);
            }
        }
        self.internal_admit_pending(pending)
    }

    fn internal_object_reference(
        &mut self,
        holder: &str,
        generation: u64,
    ) -> Result<RuntimeDamageRecipient> {
        let id = self
            .internal_identities()?
            .number(holder)
            .ok_or_else(|| invalid("missing rule object identity"))?;
        Ok(RuntimeDamageRecipient::Object {
            object: ObjectRef {
                id,
                generation: Generation(generation),
            },
        })
    }

    pub(in crate::game) fn internal_phase_event(
        &mut self,
        phase: Phase,
        before: SnapshotId,
    ) -> Result<()> {
        let actor = player_id(self.active())?;
        let static_grants_possible = self.may_have_static_grant_providers();
        let mut candidates = Vec::new();
        for seat in ["P1", "P2"] {
            for slot in self
                .zone_slots(seat, "field")
                .chain(self.zone_slots(seat, "ex"))
                .chain(self.zone_slots(seat, "cemetery"))
            {
                let slot = slot?;
                let holder = self.slot_id(slot)?;
                let object = self.object(slot)?;
                let zone = match object.zone.as_str() {
                    "ex" => ZoneKind::Ex,
                    "cemetery" => ZoneKind::Cemetery,
                    _ => ZoneKind::Field,
                };
                if !static_grants_possible
                    && self
                        .admitted_front_without_local_definitions(slot, object)
                        .is_some_and(|card| !card.front_observes_phase(zone))
                {
                    continue;
                }
                if zone == ZoneKind::Cemetery && !self.effective_printing_loaded(slot)? {
                    continue;
                }
                for ability in self.timing_abilities(slot)? {
                    let Some(trigger) = &ability.node.trigger else {
                        continue;
                    };
                    if !trigger.active_zones.contains(&zone) {
                        continue;
                    }
                    if let TriggerCondition::Event { pattern } = &trigger.on {
                        let phase_branch = fusion::patterns(pattern).iter().find_map(|branch| {
                            if let EventPattern::Phase { binding, predicate } = branch {
                                Some((binding, predicate))
                            } else {
                                None
                            }
                        });
                        let Some((binding, predicate)) = phase_branch else {
                            continue;
                        };
                        let controller = player_id(&self.object(slot)?.controller)?;
                        let player = if controller == actor {
                            PlayerRef::Controller {}
                        } else {
                            opponent()
                        };
                        if *predicate == phase_predicate(*binding, phase, None)
                            || *predicate == phase_predicate(*binding, phase, Some(player))
                        {
                            candidates.push((holder.to_owned(), ability));
                        }
                    }
                }
            }
        }
        if candidates.is_empty() && !self.has_delayed_phase(phase, actor) {
            return Ok(());
        }
        let event = PhaseEvent {
            turn: TurnId(self.state.schedule.current()?),
            player: actor,
            phase,
            edge: Edge::Begin,
        };
        let rule = self.rule_id(match phase {
            Phase::Main => "7.3.1",
            Phase::End => "7.4.1",
            Phase::Start => return Err(unsupported("start phase event")),
        })?;
        let header = self.pending_header(actor, Cause::Rule { rule }, None, before)?;
        let mut pending = self.delayed_phase_pending(event, &header)?;
        for (holder, ability) in candidates {
            let source = self.internal_effective_source(&holder, &ability)?;
            let additional = self.additional_phase_triggers(phase, source.controller)?;
            let total = additional
                .checked_add(1)
                .ok_or_else(|| invalid("trigger multiplicity overflow"))?;
            for _ in 0..total {
                pending.push(self.timing_occurrence(
                    &holder,
                    ability.clone(),
                    &header,
                    Event::Phase { event },
                )?);
            }
        }
        self.internal_admit_pending(pending)
    }
}

pub(super) fn is_timing(ability: &Ability) -> bool {
    fusion::has_phase(ability)
        || matches!(
            ability.trigger.as_ref().map(|t| &t.on),
            Some(TriggerCondition::Event {
                pattern: EventPattern::Attack { .. }
                    | EventPattern::Phase { .. }
                    | EventPattern::Evolve { .. }
                    | EventPattern::Damage { .. }
                    | EventPattern::LifeChange { .. }
            })
        )
}
