use super::{
    Arithmetic, Binding, BindingKind, Bool, BoolRead, Cardinality, Checked, Checker, Expr, Holder,
    Int, IntFrozen, IntOperation, IntRead, MeasuredReceipt, MeasuredReceiptList, Nat, NatFrozen,
    NatOperation, NatRead, ObjectOperand, ObjectReceipt, ObjectReceiptList, ObjectRef, ObjectView,
    PlayerRef, PlayerRelation, PlayerSet, Predicate, SelectionView, Selector, WellFormedReason,
};
use crate::ir::events::attack::target_plan;
use crate::ir::events::numbers;
use crate::ir::history_turn::HistoryPlan;
use crate::ir::history_turn::public::damaged_plan;
use crate::ir::public_numbers;
use crate::ir::{
    AbilitiesRead, AbilityPredicate, AbilityReference, BoolFrozen, CaptureTime, CharacteristicView,
    EventPattern, EvolutionRead, ExecutionRef, HistoryCount, HistoryQuery, NumberRead,
    NumericProperty, PaymentReference, PlayerRead, PostureRead, SpellCountTime,
};
use crate::ir::{
    CardKind, CardName, ClassRead, DiscardOutcome, Info, KindRead, LkiReason, MemberProjection,
    MovementReceipt, NameOperation, NamesRead, ObjectFrozen, ReceiptLocation, RuntimeObjectView,
    TraitId, TraitsRead, Visibility,
};
use crate::ir::{ObjectRelation, stat_presence};

use core::any::TypeId;

impl Checker {
    pub(super) fn integer(&mut self, expression: &Expr<Int>) -> Checked {
        if self.event_capture() && matches!(expression, Expr::Live(_)) {
            return self.reject();
        }
        match expression {
            Expr::Literal(_) => Ok(()),
            Expr::Bound(binding) => self.scalar(*binding),
            Expr::Captured(reference) => {
                self.reference(reference.binding, BindingKind::Capture)?;
                self.visible(self.env.access.get(&reference.binding.key()))
            }
            Expr::Live(read) => match read.as_ref() {
                IntRead::PlayerResource { player, .. } => self.player(player),
                IntRead::HistorySum { query } => self.numeric_history(query),
            },
            Expr::Frozen(read) => match read.as_ref() {
                IntFrozen::PaidMaterialActs { receipt } => {
                    self.receipt(receipt)?;
                    if matches!(receipt.location(), ReceiptLocation::Local { .. }) {
                        Ok(())
                    } else {
                        Err(self.error(WellFormedReason::UnavailableReceipt))
                    }
                }
                IntFrozen::PaidMaterialNumber { receipt, property } => {
                    self.paid_material_number(receipt, *property)
                }
                IntFrozen::ReceiptRequested { receipt } => self.measured(receipt),
                IntFrozen::DiscardedCost { receipt } => {
                    self.receipt(receipt)?;
                    if !matches!(receipt.location(), ReceiptLocation::Local { id } if self.env.single_discards.contains(id))
                    {
                        return self.reject();
                    }
                    Ok(())
                }
                IntFrozen::StatBefore { facet } | IntFrozen::StatAfter { facet } => {
                    self.event_field(*facet)
                }
                IntFrozen::LifeChangeBefore { event }
                | IntFrozen::LifeChangeAfter { event }
                | IntFrozen::LifeChangeDelta { event } => self.event_field(*event),
                IntFrozen::CounterChangeDelta { event } => self.event_field(*event),
                IntFrozen::DamageAmount { event } => self.event_field(*event),
                IntFrozen::MoveBatchCount { event } => self.event_field(*event),
                IntFrozen::StatDelta { event } => self.event_field(*event),
            },
            Expr::Compute(operation) => match operation.as_ref() {
                IntOperation::Arithmetic {
                    operation,
                    arguments,
                } => self.arithmetic(*operation, arguments),
                IntOperation::FromNat { value } => self.natural(value),
                IntOperation::Conditional {
                    condition,
                    then_value,
                    else_value,
                } => {
                    self.boolean(condition)?;
                    self.integer(then_value)?;
                    self.integer(else_value)
                }
                IntOperation::Sum { objects, property } => self.sum(objects, *property),
                IntOperation::Extremum { objects, .. } => self.selector(objects),
                IntOperation::InformationOrZero { information } => match information {
                    NumberRead::Cost { object, view } | NumberRead::Stats { object, view, .. } => {
                        if !matches!(
                            view,
                            CharacteristicView::Original | CharacteristicView::Effective
                        ) {
                            return self.reject();
                        }
                        self.information_view(object)
                    }
                },
            },
        }
    }

    fn arithmetic(&mut self, operation: Arithmetic, arguments: &[Expr<Int>]) -> Checked {
        // Author min/max take one or more operands; the other operations are fixed.
        let arity = match operation {
            Arithmetic::HalfUp => 1..=1,
            Arithmetic::Minimum | Arithmetic::Maximum => 1..=usize::MAX,
            Arithmetic::Add
            | Arithmetic::Subtract
            | Arithmetic::Multiply
            | Arithmetic::FloorDivide => 2..=2,
        };
        if !arity.contains(&arguments.len()) {
            return Err(self.error(WellFormedReason::ArithmeticArity));
        }
        if operation == Arithmetic::FloorDivide {
            match arguments.last() {
                Some(Expr::Literal(Int(divisor))) if *divisor > 0 => {}
                Some(Expr::Literal(_)) => {
                    return Err(self.error(WellFormedReason::InvalidDivisor));
                }
                _ => return self.reject(),
            }
        }
        for argument in arguments {
            self.integer(argument)?;
        }
        Ok(())
    }

    /// A printed cost may outlive its card's public move, but never a private pick.
    fn sum(&mut self, objects: &Selector, property: NumericProperty) -> Checked {
        if let Selector::Bound { reference } = objects
            && property == NumericProperty::OriginalCost
            && (!self.env.public_cost_singles.contains(&reference.key())
                || self.env.access.get(&reference.key()) != Some(&Visibility::Public {}))
        {
            return self.reject();
        }
        self.selector(objects)
    }

    fn history_count_read(&mut self, query: &HistoryQuery, count: HistoryCount) -> Checked {
        let plan = HistoryPlan::compile(query);
        if (matches!(query.pattern, EventPattern::Discard { .. })
            || matches!(
                &plan,
                Some(
                    HistoryPlan::PlayedFiltered { .. }
                        | HistoryPlan::LimitBreak
                        | HistoryPlan::QuickActivation { .. }
                )
            ))
            && count != HistoryCount::Facts
        {
            return self.reject();
        }
        if matches!(&plan, Some(HistoryPlan::Lesson(_))) {
            return self.reject();
        }
        self.history(query)
    }

    pub(super) fn natural(&mut self, expression: &Expr<Nat>) -> Checked {
        if self.event_capture()
            && matches!(expression, Expr::Live(_))
            && self.event_history.is_none()
        {
            return self.reject();
        }
        match expression {
            Expr::Literal(_) => Ok(()),
            Expr::Bound(binding) => self.scalar(*binding),
            Expr::Captured(reference) => {
                self.reference(reference.binding, BindingKind::Capture)?;
                self.visible(self.env.access.get(&reference.binding.key()))
            }
            Expr::Frozen(read) => match read.as_ref() {
                NatFrozen::SnapshotCounter { object, .. } => self.projection(object),
                NatFrozen::ReceiptActual { receipt } => self.measured(receipt),
                NatFrozen::SearchFoundCount { found } => self.scalar(*found),
                NatFrozen::SearchRevealedCount { revealed } => self.scalar(*revealed),
                NatFrozen::SpellChain {
                    player,
                    execution,
                    at,
                }
                | NatFrozen::NecroCharge {
                    player,
                    execution,
                    at,
                } => {
                    let resolution = matches!(read.as_ref(), NatFrozen::SpellChain { .. })
                        && *at == SpellCountTime::AtResolution
                        && matches!(self.capture_time, Some(CaptureTime::AtResolution { .. }));
                    let play = self.play_entry.is_some() && self.count_time == Some(*at);
                    if *execution != (ExecutionRef::Current {}) || !(resolution || play) {
                        return Err(self.error(WellFormedReason::CaptureTiming));
                    }
                    self.player(player)
                }
                NatFrozen::EarthRiteRemovedStack { component } => self.event_field(*component),
                NatFrozen::DiceAcceptedAttempt { event } | NatFrozen::DiceValue { event } => {
                    self.event_field(*event)
                }
                NatFrozen::TargetedTargetSlot { event } => self.event_field(*event),
                NatFrozen::DrawOrdinal { event } => self.event_field(*event),
                NatFrozen::CounterChangeBefore { event }
                | NatFrozen::CounterChangeAfter { event } => self.event_field(*event),
                NatFrozen::AttackOrdinal { event } => self.event_field(*event),
                NatFrozen::RaceOrdinal { event } => self.event_field(*event),
            },
            Expr::Live(read) => self.natural_read(read),
            Expr::Compute(operation) => match operation.as_ref() {
                NatOperation::ReceiptCount {
                    receipt,
                    projection,
                    member,
                    predicate,
                } => self.receipt_member_condition(receipt, *projection, *member, predicate),
                NatOperation::ReceiptActualSum { receipts } => match receipts {
                    MeasuredReceiptList::Cards { receipts } => {
                        self.reference(*receipts, BindingKind::Value)
                    }
                    MeasuredReceiptList::Damage { receipts } => {
                        self.reference(*receipts, BindingKind::Value)
                    }
                    MeasuredReceiptList::Counters { receipts } => {
                        self.reference(*receipts, BindingKind::Value)
                    }
                },
                NatOperation::CheckedInt { value } => self.integer(value),
                NatOperation::Count { objects } | NatOperation::DistinctCount { objects, .. } => {
                    self.selector(objects)
                }
                NatOperation::Conditional {
                    condition,
                    then_value,
                    else_value,
                } => {
                    self.boolean(condition)?;
                    self.natural(then_value)?;
                    self.natural(else_value)
                }
            },
        }
    }

    fn natural_read(&mut self, read: &NatRead) -> Checked {
        match read {
            NatRead::ZoneCount { selector }
                if !self.event_capture() && public_numbers::hand_count(selector) =>
            {
                // A public length read grants no visibility to the hand's members.
                self.selector_members(selector)
            }
            NatRead::ZoneCount { selector } => self.selector(selector),
            NatRead::Counter { holder, .. } => self.holder(holder),
            NatRead::OtherHandCount { player, excluding } => {
                self.player(player)?;
                self.object(excluding)
            }
            NatRead::ZoneCapacity { player, .. } | NatRead::TurnOrdinal { player } => {
                self.player(player)
            }
            NatRead::HistoryCount { query, count } => self.history_count_read(query, *count),
            NatRead::SourceAttacksThisTurn {} => Ok(()),
            NatRead::Combo { player, execution } => {
                if *execution != (ExecutionRef::Current {}) {
                    return self.reject();
                }
                self.player(player)
            }
        }
    }

    pub(super) fn boolean(&mut self, expression: &Expr<Bool>) -> Checked {
        if let Some(read) = super::super::paid_names::comparison(expression)
            && !super::super::paid_names::receipt_id(read.receipt)
                .is_some_and(|id| self.env.name_payments.contains(&id))
        {
            return Err(self.error(WellFormedReason::UnavailableReceipt));
        }
        if self.event_capture() && matches!(expression, Expr::Live(_)) {
            return self.reject();
        }
        match expression {
            Expr::Literal(_) => Ok(()),
            Expr::Bound(binding) => self.scalar(*binding),
            Expr::Captured(reference) => {
                self.reference(reference.binding, BindingKind::Capture)?;
                self.visible(self.env.access.get(&reference.binding.key()))
            }
            Expr::Live(read) => match read.as_ref() {
                BoolRead::Awakening { player }
                | BoolRead::Crimson { player }
                | BoolRead::LeaderClass { player, .. }
                | BoolRead::OwnTurn { player } => self.player(player),
                BoolRead::CardPlayOrigin {
                    execution: ExecutionRef::Current {},
                    ..
                }
                | BoolRead::PhysicalSourceInZone { .. }
                | BoolRead::CopiedEvolutionTime {} => Ok(()),
                BoolRead::State { object, .. } => self.view(object),
                BoolRead::FieldEntryOrigin { object, .. }
                | BoolRead::FieldEntryMethod { object, .. }
                | BoolRead::LimitBreak { object, .. } => self.object(object),
                BoolRead::HistoryExists { query } => self.history(query),
                BoolRead::LegalAttack {
                    attacker,
                    ignore_querying_clause,
                } => {
                    if !self.effect_ids.insert(*ignore_querying_clause) {
                        return self.reject();
                    }
                    self.object(attacker)
                }
                BoolRead::CardPlayOrigin { .. } | BoolRead::CardPlayTarget { .. } => self.reject(),
            },
            Expr::Frozen(read) => match read.as_ref() {
                BoolFrozen::EvolutionSucceeded { receipt } => self.receipt(receipt),
                BoolFrozen::PaymentComplete {
                    receipt: PaymentReference::Local { receipt },
                } => self.receipt(receipt),
                BoolFrozen::PaymentsComplete { receipts, .. } => {
                    self.reference(*receipts, BindingKind::Value)
                }
                BoolFrozen::PaymentZero { event } | BoolFrozen::PaymentReplaced { event } => {
                    self.event_field(*event)
                }
                BoolFrozen::DriveGainedFirstGain { event } => self.event_field(*event),
                BoolFrozen::DriveCheckedTriggerAccepted { event } => self.event_field(*event),
                BoolFrozen::EntryAdditionalMaterial { event, name, .. } => {
                    if name.0.is_empty() {
                        return self.reject();
                    }
                    self.event_field(*event)
                }
                BoolFrozen::PaymentComplete {
                    receipt: PaymentReference::CardPlay { face, receipt },
                } if self.capture_time.is_none()
                    // Play-time reads see the accepted declaration; a failed payment reverts the play.
                    && matches!(self.count_time, None | Some(SpellCountTime::AtPlay))
                    && self.env.chooser.is_none()
                    && self.card_payment_body.as_ref() == Some(face)
                    && self.card_payments.get(&face.0) == Some(receipt) =>
                {
                    Ok(())
                }
                BoolFrozen::PaymentComplete { .. } => self.reject(),
            },
            Expr::Compute(predicate) => self.predicate(predicate),
        }
    }

    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "Only explicitly supported shapes pass this gate."
    )]
    #[expect(
        clippy::too_many_lines,
        reason = "The predicate dispatch checks each operand's type and authority together."
    )]
    fn predicate(&mut self, expression: &Predicate) -> Checked {
        match expression {
            Predicate::ClassEquals {
                left: Expr::Live(read),
                right: Expr::Literal(Info::Present(_)),
            } if !self.event_capture() => self.class_predicate(read),
            Predicate::And { predicates } | Predicate::Or { predicates } => {
                for predicate in predicates {
                    self.boolean(predicate)?;
                }
                Ok(())
            }
            Predicate::Not { predicate } => self.boolean(predicate),
            Predicate::HasInfo { information } => self.stat_presence_condition(information),
            Predicate::CompareInt { left, right, .. } => {
                self.integer(left)?;
                self.integer(right)
            }
            Predicate::CompareNat { left, right, .. } => {
                self.natural(left)?;
                self.natural(right)
            }
            Predicate::Exists { objects } => self.selector(objects),
            Predicate::PostureEquals {
                left: Expr::Live(read),
                right: Expr::Literal(_),
            } if !self.event_capture() => {
                let PostureRead::Posture { object } = read.as_ref();
                self.view(object)
            }
            Predicate::EvolutionEquals {
                left: Expr::Live(read),
                right: Expr::Literal(_),
            } if !self.event_capture() => {
                let EvolutionRead::Evolution { object } = read.as_ref();
                self.view(object)
            }
            Predicate::KindEquals { left, right } => {
                self.card_kind(left)?;
                self.card_kind(right)
            }
            Predicate::MemberOf { object, set } => {
                self.object(object)?;
                self.selector(set)
            }
            Predicate::All {
                objects,
                binding,
                predicate,
            }
            | Predicate::Any {
                objects,
                binding,
                predicate,
            } => {
                self.selector(objects)?;
                self.candidate(*binding, predicate)
            }
            Predicate::HasAbility {
                abilities,
                predicate,
            } => self.keyword_ability(abilities, predicate),
            Predicate::HasTrait { traits, .. } => self.traits(traits),
            Predicate::NameContains {
                object,
                name: Expr::Literal(_),
            } => self.view(object),
            Predicate::NamesIntersect { left, right } => {
                self.names(left)?;
                self.names(right)
            }
            Predicate::NameEquals { object, name } => {
                self.information_view(object)?;
                self.name(name)
            }
            Predicate::ReceiptAny {
                receipt,
                projection,
                member,
                predicate,
            } => self.receipt_member_condition(receipt, *projection, *member, predicate),
            Predicate::SearchFoundAny {
                found,
                object,
                predicate,
            } => {
                self.reference(*found, BindingKind::Value)?;
                self.visible_object(self.env.access.get(&found.key()))?;
                self.candidate(*object, predicate)
            }
            Predicate::EvolutionEquals { .. }
            | Predicate::RecipientIsFollower { .. }
            | Predicate::PhaseEquals { .. }
            | Predicate::ZoneEquals { .. }
            | Predicate::EventCause { .. }
            | Predicate::Equal { .. }
            | Predicate::PlayerEquals { .. }
            | Predicate::PlayerIn { .. }
            | Predicate::AnyStatFacet { .. }
            | Predicate::AnySnapshot { .. }
            | Predicate::AnyMove { .. }
            | Predicate::MoveSucceeded { .. }
            | Predicate::ObjectEquals { .. } => self.event_predicate(expression),
            _ => self.reject(),
        }
    }

    fn stat_presence_condition(&self, information: &NumberRead) -> Checked {
        if !stat_presence::supported(information) {
            return self.reject();
        }
        let NumberRead::Stats { object, .. } = information else {
            return self.reject();
        };
        if let ObjectView::Current { object } = object
            && let ObjectOperand::Selected { selection } = object.as_ref()
            && !self.env.public_board_singles.contains(&selection.key())
        {
            return self.reject();
        }
        self.information_view(object)
    }

    fn class_predicate(&self, read: &ClassRead) -> Checked {
        let ClassRead::Class { object, view } = read;
        if !matches!(
            view,
            CharacteristicView::Original | CharacteristicView::Effective
        ) {
            return self.reject();
        }
        self.view(object)
    }

    fn keyword_ability(
        &self,
        abilities: &Expr<Vec<AbilityReference>>,
        predicate: &AbilityPredicate,
    ) -> Checked {
        let Expr::Live(read) = abilities else {
            return self.reject();
        };
        if self.event_capture()
            || predicate.kind.is_some()
            || predicate.keyword.is_none()
            || !predicate.except.is_empty()
            || predicate.holder.is_some()
            || predicate.origin.is_some()
        {
            return self.reject();
        }
        let AbilitiesRead::Abilities { object, view } = read.as_ref();
        if !matches!(
            view,
            CharacteristicView::Original | CharacteristicView::Effective
        ) {
            return self.reject();
        }
        self.view(object)
    }

    fn traits(&self, traits: &Expr<Vec<TraitId>>) -> Checked {
        match traits {
            Expr::Literal(_) => Ok(()),
            Expr::Live(read) if !self.event_capture() => {
                let TraitsRead::Traits { object, view } = read.as_ref();
                if !matches!(
                    view,
                    CharacteristicView::Original | CharacteristicView::Effective
                ) {
                    return self.reject();
                }
                self.view(object)
            }
            Expr::Frozen(_) => self.projection(traits),
            Expr::Live(_) | Expr::Captured(_) | Expr::Bound(_) | Expr::Compute(_) => self.reject(),
        }
    }

    pub(super) fn name(&self, expression: &Expr<CardName>) -> Checked {
        match expression {
            Expr::Literal(_) => Ok(()),
            Expr::Captured(reference) => {
                self.reference(reference.binding, BindingKind::Capture)?;
                self.visible(self.env.access.get(&reference.binding.key()))
            }
            Expr::Compute(operation) => match operation.as_ref() {
                NameOperation::UniqueName {
                    object:
                        ObjectView::LastKnown {
                            object,
                            reason: LkiReason::ZoneExit,
                        },
                } if self.capture_time.is_none()
                    && matches!(object.as_ref(), ObjectOperand::FromExpression { value } if matches!(value.as_ref(), Expr::Frozen(frozen) if matches!(frozen.as_ref(), ObjectFrozen::LeaveFieldObjectBefore { .. }))) =>
                {
                    self.object(object)
                }
                NameOperation::UniqueName { object } => self.information_view(object),
            },
            Expr::Bound(binding) => {
                self.reference(*binding, BindingKind::Value)?;
                self.visible(self.env.access.get(&binding.key()))
            }
            Expr::Frozen(_) | Expr::Live(_) => self.reject(),
        }
    }

    pub(super) fn names(&self, expression: &Expr<Vec<CardName>>) -> Checked {
        match expression {
            Expr::Literal(_) => Ok(()),
            Expr::Live(read) if !self.event_capture() => {
                let NamesRead::Names { object } = read.as_ref();
                self.information_view(object)
            }
            Expr::Frozen(_) => self.projection(expression),
            Expr::Captured(reference) => {
                self.reference(reference.binding, BindingKind::Capture)?;
                self.visible(self.env.access.get(&reference.binding.key()))
            }
            Expr::Live(_) | Expr::Bound(_) | Expr::Compute(_) => self.reject(),
        }
    }

    fn card_kind(&self, value: &Expr<CardKind>) -> Checked {
        match value {
            Expr::Literal(_) => Ok(()),
            Expr::Live(read) if !self.event_capture() => {
                let KindRead::Kind { object, view } = read.as_ref();
                if !matches!(
                    view,
                    CharacteristicView::Original | CharacteristicView::Effective
                ) {
                    return self.reject();
                }
                self.view(object)
            }
            Expr::Frozen(_) => self.projection(value),
            Expr::Live(_) | Expr::Captured(_) | Expr::Bound(_) | Expr::Compute(_) => self.reject(),
        }
    }

    fn scalar<T>(&self, binding: Binding<T>) -> Checked
    where
        T: 'static,
    {
        self.reference(binding, BindingKind::Value)?;
        self.visible(self.env.access.get(&binding.key()))
    }

    pub(super) fn player(&mut self, player: &PlayerRef) -> Checked {
        match player {
            PlayerRef::ProposedDamageRecipient {}
            | PlayerRef::ProposedDamageController {}
            | PlayerRef::ProposedMoveController {} => self.reject(),
            PlayerRef::Controller {} | PlayerRef::Owner {} | PlayerRef::Active {} => Ok(()),
            PlayerRef::Bound { binding } => self.reference(*binding, BindingKind::Value),
            PlayerRef::RequireOne { players } => self.players(players),
            // Snapshot roles retain their event-time identity even when control later changes.
            PlayerRef::FromExpression { value } if matches!(value.as_ref(), Expr::Live(read) if matches!(read.as_ref(), PlayerRead::Role { object: ObjectView::Snapshot { .. }, .. })) => {
                self.player_value(value)
            }
            // A Live role can change mid-resolution, so it cannot name a stable audience or actor.
            PlayerRef::FromExpression { value } if matches!(**value, Expr::Live(_)) => {
                self.reject()
            }
            PlayerRef::FromExpression { value } => self.player_value(value),
        }
    }

    pub(super) fn players(&mut self, players: &PlayerSet) -> Checked {
        self.cardinality(players.cardinality)?;
        if players.relation == PlayerRelation::Bound {
            return self.reject();
        }
        self.player(&players.relative_to)
    }

    pub(super) fn cardinality(&self, cardinality: Cardinality) -> Checked {
        if cardinality
            .maximum
            .is_some_and(|maximum| maximum.0 < cardinality.minimum.0)
        {
            return Err(self.error(WellFormedReason::InvalidCardinality));
        }
        Ok(())
    }

    pub(super) fn holder(&mut self, holder: &Holder) -> Checked {
        match holder {
            Holder::Object { object } => self.object(object),
            Holder::Player { player } => self.player(player),
            Holder::FromExpression { .. } => self.reject(),
        }
    }

    pub(super) fn object(&self, object: &ObjectOperand) -> Checked {
        match object {
            ObjectOperand::Selected { selection } => {
                self.reference(*selection, BindingKind::Value)?;
                self.selection_visibility(&Selector::Bound {
                    reference: *selection,
                })
            }
            ObjectOperand::SourceHolder {} => Ok(()),
            ObjectOperand::Bound { binding } => {
                self.reference(*binding, BindingKind::Value)?;
                if self.env.chooser.is_some()
                    && !self.env.choice_candidates.contains(&binding.key())
                {
                    self.visible_object(self.env.access.get(&binding.key()))?;
                }
                Ok(())
            }
            ObjectOperand::FollowEventMove { event } => self.follow_event(*event),
            ObjectOperand::FromExpression { value }
                if self.env.chooser.is_none()
                    && self.env.trigger_subject.as_ref() == Some(value.as_ref()) =>
            {
                self.projection(value)
            }
            ObjectOperand::FromExpression { .. }
            | ObjectOperand::Target { .. }
            | ObjectOperand::Moved { .. } => self.reject(),
        }
    }

    pub(super) fn information_view(&self, view: &ObjectView) -> Checked {
        if matches!(view, ObjectView::SourceInformation {}) {
            if self.source_information_entry && !self.event_capture() {
                Ok(())
            } else {
                self.reject()
            }
        } else if let Some(key) =
            numbers::key(view).filter(|_| !self.event_capture() && self.env.chooser.is_none())
        {
            if !self.env.trigger_events.contains(&key) {
                return self.reject();
            }
            let (ObjectView::LastKnown { object, .. } | ObjectView::EventSnapshot { object, .. }) =
                view
            else {
                return self.reject();
            };
            self.object(object)
        } else {
            self.view(view)
        }
    }

    pub(super) fn view(&self, view: &ObjectView) -> Checked {
        match view {
            ObjectView::Selected { selection }
                if matches!(self.capture_time, Some(CaptureTime::AtSelection { .. })) =>
            {
                self.reference(*selection, BindingKind::Value)?;
                self.selection_visibility(&Selector::Bound {
                    reference: *selection,
                })
            }
            ObjectView::Snapshot { value } => self.projection(value),
            ObjectView::Current { object } if !self.event_capture() => self.object(object),
            ObjectView::EventSnapshot {
                object,
                event,
                policy,
            } if self.capture_time
                == Some(CaptureTime::AtEvent {
                    event: *event,
                    policy: *policy,
                }) =>
            {
                self.object(object)
            }
            ObjectView::SourceInformation {}
            | ObjectView::Selected { .. }
            | ObjectView::Current { .. }
            | ObjectView::LastKnown { .. }
            | ObjectView::EventSnapshot { .. } => self.reject(),
        }
    }

    pub(super) fn selector(&mut self, selector: &Selector) -> Checked {
        if let Some((event, candidate)) = target_plan(selector) {
            if self.env.chooser.is_some() || !self.env.trigger_events.contains(&event.key()) {
                return self.reject();
            }
            self.reference(event, BindingKind::Value)?;
            return self.candidate(candidate, &Expr::Literal(Bool(true)));
        }
        if let Some((candidate, event)) = damaged_plan(selector) {
            if self.event_capture() || self.env.chooser.is_some() {
                return self.reject();
            }
            return self.isolated(|checker| {
                checker.define(candidate, BindingKind::Value)?;
                checker.define(event, BindingKind::Value)
            });
        }
        // This slice has object snapshots, but no event-scoped collection read.
        if self.event_capture() {
            return self.reject();
        }
        self.selection_visibility(selector)?;
        self.selector_members(selector)
    }

    fn selector_members(&mut self, selector: &Selector) -> Checked {
        match selector {
            Selector::SearchFound { found } => self.reference(*found, BindingKind::Value),
            Selector::SearchRevealed { revealed } => self.reference(*revealed, BindingKind::Value),
            Selector::Bound { reference } => self.reference(*reference, BindingKind::Value),
            Selector::Captured { reference } => {
                self.reference(reference.binding, BindingKind::Capture)
            }
            Selector::Objects { objects } => {
                for object in objects {
                    self.object(object)?;
                }
                Ok(())
            }
            Selector::Zone {
                players,
                view: SelectionView::Current {},
                binding,
                predicate,
                ..
            } => {
                self.players(players)?;
                self.candidate(*binding, predicate)
            }
            Selector::Filter {
                input,
                binding,
                predicate,
            } => self.filtered_candidate(input, *binding, predicate),
            Selector::Union { sets } | Selector::Intersection { sets } => {
                if sets.is_empty() {
                    return self.reject();
                }
                for set in sets {
                    self.selector(set)?;
                }
                Ok(())
            }
            Selector::Difference { input, except } => {
                self.selector(input)?;
                self.selector(except)
            }
            Selector::Ordered { zone, count, .. } => {
                self.player(&zone.player)?;
                self.natural(count)
            }
            Selector::Created { receipt } => self.receipt(receipt),
            Selector::ReceiptMembers {
                receipt,
                projection,
            } => self.selector_receipt(receipt, *projection),
            Selector::CollectedMembers { receipts, .. } => match receipts {
                ObjectReceiptList::Look { receipts } => {
                    self.reference(*receipts, BindingKind::Value)
                }
                ObjectReceiptList::Flip { receipts } => {
                    self.reference(*receipts, BindingKind::Value)
                }
                ObjectReceiptList::Token { receipts } => {
                    self.reference(*receipts, BindingKind::Value)
                }
                ObjectReceiptList::Batch { receipts } => {
                    self.reference(*receipts, BindingKind::Value)
                }
            },
            Selector::Extremum { input, .. } => self.selector(input),
            Selector::MoveAfter {
                receipt,
                permission,
            } => {
                self.follow_permission(*permission)?;
                self.movement_receipt(receipt)
            }
            Selector::MoveAfterAll {
                receipts,
                permission,
                ..
            } => {
                self.follow_permission(*permission)?;
                self.movement_receipts(*receipts)
            }
            Selector::Relation {
                object: view @ ObjectView::Current { object },
                relation: ObjectRelation::Equipment,
            } if object.as_ref() == &ObjectOperand::SourceHolder {} => self.view(view),
            Selector::Zone { .. } | Selector::Relation { .. } => self.reject(),
        }
    }

    fn receipt_member_condition(
        &mut self,
        receipt: &ObjectReceipt,
        projection: MemberProjection,
        member: Binding<RuntimeObjectView>,
        predicate: &Expr<Bool>,
    ) -> Checked {
        if let ObjectReceipt::Fusion { receipt } = receipt {
            if projection != MemberProjection::Before
                || !matches!(receipt.location(), ReceiptLocation::Local { .. })
            {
                return self.reject();
            }
            self.receipt(receipt)?;
            return self.isolated(|checker| {
                checker.save_access(member.key(), Some(Visibility::Public {}));
                checker.local_value(member, predicate)
            });
        }
        let card_discard = match (receipt, self.card_payment_body.as_ref()) {
            (
                ObjectReceipt::Movement {
                    receipt: MovementReceipt::Discard { receipt },
                },
                Some(face),
            ) if self.capture_time.is_none()
                && self.count_time.is_none()
                && self.env.chooser.is_none() =>
            {
                match receipt.location() {
                    ReceiptLocation::Local { id }
                        if self.card_discards.get(&face.0) == Some(id) =>
                    {
                        Some(*id)
                    }
                    ReceiptLocation::Local { .. } | ReceiptLocation::Iteration { .. } => None,
                }
            }
            _ => None,
        };
        self.isolated(|checker| {
            if let Some(id) = card_discard {
                checker
                    .env
                    .receipts
                    .insert(id, TypeId::of::<DiscardOutcome>());
                checker
                    .env
                    .movement_before_access
                    .insert(id, Visibility::Public {});
            }
            let selector = Selector::ReceiptMembers {
                receipt: receipt.clone(),
                projection,
            };
            checker.selector(&selector)?;
            checker.selection_visibility(&selector)?;
            let access = checker.infer_access(|probe| probe.selection_visibility(&selector));
            checker.save_access(member.key(), access);
            checker.local_value(member, predicate)
        })
    }

    fn selector_receipt(&self, receipt: &ObjectReceipt, projection: MemberProjection) -> Checked {
        match receipt {
            ObjectReceipt::Look { receipt } => self.receipt(receipt),
            ObjectReceipt::Random { receipt } => {
                if projection != MemberProjection::Before
                    || !matches!(receipt.location(), ReceiptLocation::Local { .. })
                {
                    return self.reject();
                }
                self.receipt(receipt)
            }
            ObjectReceipt::Reveal { receipt } => {
                if projection != MemberProjection::Before
                    || !matches!(receipt.location(), ReceiptLocation::Local { .. })
                {
                    return self.reject();
                }
                self.receipt(receipt)
            }
            ObjectReceipt::RevealUntil { receipt, .. } => {
                if projection != MemberProjection::Before
                    || !matches!(receipt.location(), ReceiptLocation::Local { .. })
                {
                    return self.reject();
                }
                self.receipt(receipt)
            }
            ObjectReceipt::Flip { receipt } => self.receipt(receipt),
            ObjectReceipt::Token { receipt } => self.receipt(receipt),
            ObjectReceipt::Batch { receipt } => self.receipt(receipt),
            ObjectReceipt::Movement { receipt } => {
                if projection != MemberProjection::Before {
                    return self.reject();
                }
                self.movement_receipt(receipt)
            }
            ObjectReceipt::TransformBanished { .. }
            | ObjectReceipt::TransformCreated { .. }
            | ObjectReceipt::Fusion { .. } => self.reject(),
        }
    }

    pub(super) const fn event_capture(&self) -> bool {
        matches!(self.capture_time, Some(CaptureTime::AtEvent { .. }))
    }

    fn filtered_candidate(
        &mut self,
        input: &Selector,
        binding: Binding<ObjectRef>,
        predicate: &Expr<Bool>,
    ) -> Checked {
        self.selector(input)?;
        self.isolated(|checker| {
            if matches!(
                input,
                Selector::ReceiptMembers {
                    receipt: ObjectReceipt::Movement {
                        receipt: MovementReceipt::Destroy { .. }
                    },
                    projection: MemberProjection::Before,
                }
            ) {
                checker.env.destroyed_before.insert(binding.key());
            }
            checker.candidate(binding, predicate)
        })
    }

    pub(super) fn candidate(
        &mut self,
        binding: Binding<ObjectRef>,
        predicate: &Expr<Bool>,
    ) -> Checked {
        self.isolated(|checker| {
            let scope = binding.key().0;
            if scope != checker.env.scope && !checker.scopes.insert(scope) {
                return Err(checker.error(WellFormedReason::DuplicateScope));
            }
            checker.env.scope = scope;
            checker.define(binding, BindingKind::Value)?;
            if checker.env.chooser.is_some() {
                checker.env.choice_candidates.insert(binding.key());
            }
            checker.boolean(predicate)
        })
    }

    fn measured(&mut self, receipt: &MeasuredReceipt) -> Checked {
        match receipt {
            MeasuredReceipt::Payment { receipt, .. } => {
                self.boolean(&Expr::Frozen(Box::new(BoolFrozen::PaymentComplete {
                    receipt: receipt.clone(),
                })))
            }
            MeasuredReceipt::Cards { receipt } => self.receipt(receipt),
            MeasuredReceipt::Damage { receipt } => self.receipt(receipt),
            MeasuredReceipt::Counters { receipt } => {
                self.receipt(receipt)?;
                if matches!(receipt.location(), ReceiptLocation::Local {id} if self.env.paid_counters.contains(id))
                {
                    Ok(())
                } else {
                    self.reject()
                }
            }
        }
    }
}
