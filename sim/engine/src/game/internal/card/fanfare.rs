use super::PrintedInstanceKey;
use super::{
    Ability, AbilityId, AbilityInstanceId, AbilityOrigin, Expr, Game, Generation, ObjectRef,
    PlayerId, Result, RuntimeAbilitySource, Step, ZoneKind, invalid, json, seat_name, take,
    unsupported,
};
use crate::catalog::PrintingSlot;
use crate::game::internal::PlayPhase;
use crate::game::internal::processing::enter_play_phase;
use crate::game::internal::processing::entry_additional_payment;
use crate::game::object_table::{ObjectIdentities, ObjectSlot};
use crate::game::rule_event::{EventCause, RuleEvent};
use crate::ir::LimitSpec;
use crate::ir::ObjectId;
use crate::ir::optional_payment;
use crate::ir::{
    EventPattern, EventSnapshotPolicy, KeywordId, ObjectFrozen, Predicate, ReceiptId,
    TriggerAggregation, TriggerCondition,
};
use alloc::sync::Arc;

#[derive(Clone, Copy)]
pub(in crate::game::internal) struct PrintedHolder {
    slot: ObjectSlot,
    generation: u64,
    printing: PrintingSlot,
    face: usize,
    id: ObjectId,
}

impl PrintedHolder {
    pub(in crate::game::internal) const fn key(&self, definition: AbilityId) -> PrintedInstanceKey {
        (
            self.slot,
            self.generation,
            self.printing,
            self.face,
            definition,
        )
    }
}

pub(super) fn check_header(ability: &Ability) -> Result<()> {
    let Some(trigger) = &ability.trigger else {
        return Err(unsupported("missing fanfare trigger"));
    };
    let TriggerCondition::Event {
        pattern: EventPattern::EnterField { binding, predicate },
    } = &trigger.on
    else {
        return Err(unsupported("fanfare trigger pattern"));
    };
    let expected = Expr::Compute(Box::new(Predicate::ObjectEquals {
        left: Expr::Frozen(Box::new(ObjectFrozen::EnterFieldObject { event: *binding })),
        right: Expr::Frozen(Box::new(ObjectFrozen::SourceHolder {})),
    }));
    if !matches!(&ability.source.origin, AbilityOrigin::Keyword { keyword: KeywordId::Fanfare, origin } if matches!(origin.as_ref(), AbilityOrigin::Printed { .. }))
        || !optional_payment::trigger_play(ability)
        || trigger.active_zones != [ZoneKind::Field]
        || trigger.view != EventSnapshotPolicy::AfterEntry
        || trigger
            .limit
            .is_some_and(|limit| !LimitSpec::is_triggered(limit))
        || trigger.aggregation != (TriggerAggregation::PerFact {})
        || *predicate != expected
    {
        return Err(unsupported("printed per-fact fanfare header"));
    }
    Ok(())
}

impl Game {
    pub(super) fn field_full(&self, seat: &str) -> bool {
        self.zone_count(seat, "field") >= 5
    }

    // `intrinsic_play_affordable` must rule out every rejection of a field card's play here.
    pub(super) fn check_field_play_capacity(&self, actor: PlayerId) -> Result<()> {
        if self.field_full(seat_name(actor)?) {
            return Err(crate::EngineFailure::IllegalPlay(
                "full field after payment".into(),
            ));
        }
        Ok(())
    }

    pub(in crate::game::internal) fn internal_field_card_finish(
        &mut self,
        execution: &mut super::Execution,
    ) -> Result<()> {
        let holder = execution.context.source.clone();
        let actor = execution.context.controller;
        let seat = seat_name(actor)?;
        let mut decision = json!({"do":"play","card":holder,"by":seat});
        if execution.nested.is_none() {
            decision["at"] = json!("main");
        }
        let mut frame = self.start_frame(&holder, serde_json::Value::Null, &decision)?;
        frame.entry_payment = entry_additional_payment(execution);
        self.check_field_play_capacity(actor)?;
        if self.internal_ward_entry_choice(execution, &holder, None)? {
            return Ok(());
        }
        let played = execution.reference(self, &holder)?;
        if let Some(nested) = execution.nested.as_mut() {
            nested.committed = true;
        }
        enter_play_phase(execution, PlayPhase::Resolve)?;
        super::super::processing::disclose_played_source(self, execution);
        execution.record_fact(
            self,
            super::Fact::CardPlayed {
                execution: execution.id,
                object: played,
                controller: actor,
            },
        );
        self.internal_commit_card_play(&holder, seat)?;
        self.internal_played_card_events(execution, ReceiptId(0))?;
        let group = self.group();
        let event = self.emit(&RuleEvent::Play { object: &holder }, &frame.cause, group);
        self.player_step_actor(&event, seat);
        self.player_play_prefix(execution.began);
        frame.cause = EventCause::Event(event);
        if execution.nested.is_some() {
            self.move_effect_playing_card(&holder, seat, "field", &frame)?;
        } else {
            self.internal_play_move(&holder, "field", &frame)?;
        }
        self.internal_ward_entry_posture(execution, played)?;
        self.internal_numeric_end_resolution(execution.id)?;
        self.internal_preventions_end_resolution(execution.id);
        let player_source = self.player_subject_before(&holder);
        let resolve_group = self.group();
        let player_step = self.emit(
            &RuleEvent::Resolve { object: &holder },
            &frame.cause,
            resolve_group,
        );
        self.player_subject_after(&player_step, player_source);
        self.player_step_actor(&player_step, seat);
        execution.record_fact(
            self,
            super::Fact::CardResolved {
                execution: execution.id,
                object: played,
                controller: actor,
            },
        );
        if execution.nested.is_some() {
            return Ok(());
        }
        self.checks()?;
        self.card_runtime.control_mut().entry_result = Some(super::CardEntry {
            execution: execution.id,
            progress: execution.progress(),
            step: Step {
                outcome: "resolved".into(),
                events: take(&mut self.emitted),
            },
            resume: if self.card_runtime.has_pending() {
                super::ResumeStage::Pending
            } else {
                self.card_runtime.control_mut().checkpoint = Some(execution.id);
                super::ResumeStage::CheckTiming
            },
        });
        Ok(())
    }

    pub(in crate::game::internal) fn internal_card_source(
        &mut self,
        holder: &str,
        definition: AbilityId,
        controller: PlayerId,
    ) -> Result<RuntimeAbilitySource> {
        let printed = self.printed_holder(holder)?;
        self.printed_source(&printed, definition, controller)
    }

    // A characteristic snapshot can reuse the holder's identity for all its printed abilities.
    pub(in crate::game::internal) fn printed_holder(
        &mut self,
        holder: &str,
    ) -> Result<PrintedHolder> {
        let slot = self.locate(holder)?;
        let identities = self.internal_identities()?;
        self.printed_holder_in(holder, slot, &identities)
    }

    pub(in crate::game::internal) fn printed_holder_in(
        &self,
        holder: &str,
        slot: ObjectSlot,
        identities: &ObjectIdentities,
    ) -> Result<PrintedHolder> {
        let generation = self.object(slot)?.generation;
        let id = identities
            .number(holder)
            .ok_or_else(|| invalid("missing holder identity"))?;
        let (_, face, printing) = self.effective_print(self.object(slot)?)?;
        // A print the catalogue resolved always has a slot there.
        let printing = printing.ok_or_else(|| invalid("unknown printing"))?;
        Ok(PrintedHolder {
            slot,
            generation,
            printing,
            face,
            id,
        })
    }

    pub(in crate::game::internal) fn printed_source(
        &mut self,
        holder: &PrintedHolder,
        definition: AbilityId,
        controller: PlayerId,
    ) -> Result<RuntimeAbilitySource> {
        let key = holder.key(definition);
        let instance = if let Some(&instance) = self.card_runtime.instances.get().get(&key) {
            instance
        } else {
            let next = self
                .card_runtime
                .next_instance
                .value()
                .checked_add(1)
                .ok_or_else(|| invalid("ability instances exhausted"))?;
            let instance = AbilityInstanceId(next);
            *self.card_runtime.next_instance_mut() = next;
            Arc::make_mut(self.card_runtime.instances_mut()).insert(key, instance);
            instance
        };
        Ok(RuntimeAbilitySource {
            holder: ObjectRef {
                id: holder.id,
                generation: Generation(holder.generation),
            },
            instance,
            controller,
            definition,
        })
    }
}
