//! Source information belongs to the checked ability execution, never to a caller's snapshot.

use super::observation::{EffectOrigin, SourceIdentity};
use super::{Execution, Game, Result, Slot, invalid, unsupported};
use crate::game::limit_break::TREASURE;
use crate::game::object_state::{Flag, ObjectNumber, ObjectText};
use crate::game::object_table::Locate;
use crate::game::player::Viewer;
use crate::game::{Frame, Object};
use crate::ir::events::numbers;
use crate::ir::events::subject::SubjectInformation;
use crate::ir::{
    Binding, Bool, CardKind, CardName, CharacteristicView, ClassId, CounterKind, ExecutionId, Expr,
    LkiReason, NameOperation, Nat, NumberRead, ObjectOperand, ObjectRef, ObjectView, Posture,
    PostureRead, Predicate, Requirement, Requirements, RuntimeAbilitySource, RuntimeObjectView,
    Selector, SnapshotId, Stat, TraitId, ZoneKind,
};
use alloc::collections::BTreeMap;

#[derive(Clone, Debug)]
pub(super) struct SourceInformation {
    // Formal completion still compares the starting source after Fusion moves it.
    binding: ObjectRef,
    holder: ObjectRef,
    event_holder: ObjectRef,
    zone: String,
    publicly_identified: bool,
    departed: Option<SourceSnapshot>,
    origin: Box<EffectOrigin>,
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::game) struct EntrySource {
    pub(super) source: RuntimeAbilitySource,
    pub(super) execution: ExecutionId,
    pub(super) traits: Vec<TraitId>,
}

#[derive(Clone, Debug)]
pub(in crate::game) struct SourceSnapshot {
    view: RuntimeObjectView,
    identity: Option<SourceIdentity>,
    original: [i64; 3],
    effective: [i64; 3],
    pub(super) zone: String,
    field_posture: Option<Posture>,
    pub(super) subject: PublicCharacteristics,
    counters: BTreeMap<String, Nat>,
    pub(super) limit_broken: bool,
}

#[derive(Clone, Debug)]
pub(super) struct PublicCharacteristics {
    pub(super) kind: Option<CardKind>,
    pub(super) token: bool,
    pub(super) class: Option<ClassId>,
    pub(super) traits: Vec<TraitId>,
    pub(super) names: Vec<CardName>,
}

impl PublicCharacteristics {
    pub(super) fn borrowed(&self) -> SubjectInformation<'_> {
        SubjectInformation {
            keywords: &[],
            original_cost: None,
            effective_cost: None,
            kind: self.kind,
            traits: &self.traits,
            names: &self.names,
            class: self.class.as_ref(),
        }
    }
}

pub(super) fn public_card_kind(card_type: &str) -> Option<CardKind> {
    match card_type {
        kind if kind.contains("フォロワー") => Some(CardKind::Follower),
        "スペル" | "スペル・トークン" | "スペル・アドバンス" => {
            Some(CardKind::Spell)
        }
        "アミュレット" | "アミュレット・トークン" | "アミュレット・エボルヴ" => {
            Some(CardKind::Amulet)
        }
        TREASURE => Some(CardKind::Treasure),
        _ => None,
    }
}

#[derive(Clone, Debug)]
pub(super) struct EventObject {
    pub(super) expression: Expr<ObjectRef>,
    pub(super) reference: ObjectRef,
    pub(super) information: Option<SourceSnapshot>,
}

/// Original is a private read elsewhere; only a checked source's own number read is exempt.
pub(super) fn source_original(requirements: &Requirements, requirement: &Requirement) -> bool {
    let at = |code: &str, path: &str| {
        requirements.required.iter().any(|other| {
            other.capability.code == code
                && other
                    .locations
                    .iter()
                    .any(|location| location.ir_path == path)
        })
    };
    requirement.capability.code == "internal.CharacteristicView.Original"
        && requirement.locations.iter().all(|location| {
            location.ir_path.strip_suffix("/view").is_some_and(|read| {
                (at("read.cost", read) || at("read.stats", read))
                    && at("reference.source-information", &format!("{read}/object"))
            })
        })
}

// A scalar count does not grant authority to select hidden objects in other contexts.
pub(super) fn count_zone(requirements: &Requirements, requirement: &Requirement) -> bool {
    matches!(
        requirement.capability.code,
        "internal.ZoneKind.Hand" | "internal.ZoneKind.Deck"
    ) && requirement.locations.iter().all(|location| {
        location
            .ir_path
            .strip_suffix("/selector/zone")
            .is_some_and(|read| {
                requirements.required.iter().any(|other| {
                    other.capability.code == "read.zone-count"
                        && other
                            .locations
                            .iter()
                            .any(|count_location| count_location.ir_path == read)
                })
            })
    })
}

impl Execution {
    pub(super) fn entry_frame(&self, game: &Game, destination: ZoneKind) -> Result<Frame> {
        let mut frame = self.frame();
        if destination == ZoneKind::Field {
            frame.entry_source = self.entry_source(game)?;
        }
        Ok(frame)
    }

    fn entry_source(&self, game: &Game) -> Result<Option<EntrySource>> {
        let Some(source) = self.ability else {
            return Ok(None);
        };
        if self.source_information.is_none() {
            return Ok(None);
        }
        Ok(Some(EntrySource {
            source,
            execution: self.id,
            traits: self.source_traits(game)?,
        }))
    }

    /// Binds the authority-derived ability source and its reference zone at body start.
    pub(super) fn bind_source(&mut self, game: &Game, source: RuntimeAbilitySource) -> Result<()> {
        let information = SourceInformation::current(game, source)?;
        self.ability = Some(source);
        self.source_information = Some(information.into());
        Ok(())
    }

    pub(super) fn source_snapshot(&self, game: &Game) -> Result<SourceSnapshot> {
        self.source_information
            .as_ref()
            .ok_or_else(|| invalid("missing ability source information producer"))?
            .snapshot(
                game,
                self.ability
                    .ok_or_else(|| invalid("missing ability source"))?,
            )
    }

    pub(super) fn departed_source_posture(&self, reference: ObjectRef) -> Option<Posture> {
        let departed = self.source_information.as_ref()?.departed.as_ref()?;
        (departed.view.object == reference)
            .then_some(departed.field_posture)
            .flatten()
    }

    pub(super) fn source_traits(&self, game: &Game) -> Result<Vec<TraitId>> {
        Ok(self.source_snapshot(game)?.subject.traits)
    }

    pub(super) fn source_counter(&self, game: &Game, kind: &CounterKind) -> Result<Nat> {
        let snapshot = self.source_snapshot(game)?;
        let key = game.catalog.keyword_id(&kind.0);
        Ok(snapshot.counters.get(&key).copied().unwrap_or(Nat(0)))
    }

    pub(super) fn selected_names(
        &self,
        game: &Game,
        selection: Binding<Selector>,
    ) -> Result<Vec<CardName>> {
        let reference = self.selected_object(game, selection)?;
        let id = self.object_id(reference)?;
        if game.object(id)?.generation != reference.generation.0 {
            return Err(invalid("stale selected name"));
        }
        Ok(game.card_names(id)?.into_iter().map(CardName).collect())
    }

    pub(super) fn name(&self, game: &Game, value: &Expr<CardName>) -> Result<CardName> {
        match value {
            Expr::Literal(name) => Ok(name.clone()),
            Expr::Bound(binding) => match self.slots.get(&binding.key()) {
                Some(Slot::Name(name)) => Ok(name.clone()),
                _ => Err(invalid("missing declared name")),
            },
            Expr::Captured(reference) => match self.slots.get(&reference.binding.key()) {
                Some(Slot::Name(name)) => Ok(name.clone()),
                _ => Err(invalid("missing captured name")),
            },
            Expr::Compute(operation) => {
                let NameOperation::UniqueName { object } = operation.as_ref();
                let names = match object {
                    ObjectView::Selected { selection } => self.selected_names(game, *selection)?,
                    ObjectView::LastKnown {
                        object,
                        reason: LkiReason::ZoneExit,
                    } => {
                        let reference = self.object(game, object)?;
                        let information = self
                            .event_reads
                            .object()
                            .filter(|subject| subject.reference == reference)
                            .and_then(|subject| subject.information.as_ref())
                            .ok_or_else(|| invalid("missing triggering subject information"))?;
                        if information.view.object != reference {
                            return Err(invalid("foreign triggering subject information"));
                        }
                        information.subject.names.clone()
                    }
                    _ => return Err(unsupported("name information view")),
                };
                match names.as_slice() {
                    [name] => Ok(name.clone()),
                    _ => Err(unsupported("a copied token requires one name")),
                }
            }
            _ => Err(unsupported("name value")),
        }
    }

    pub(super) fn source_names(&self, game: &Game) -> Result<Vec<CardName>> {
        self.source_snapshot(game)
            .map(|snapshot| snapshot.subject.names)
    }

    pub(super) fn source_before_move(
        &self,
        game: &Game,
        ids: &[String],
    ) -> Result<Vec<(ExecutionId, SourceSnapshot, ObjectRef)>> {
        let mut snapshots = Vec::new();
        if let Some(information) = &self.source_information
            && information.departed.is_none()
        {
            let departing = if ids.iter().any(|id| id == &self.context.source) {
                Some(information.holder)
            } else {
                information
                    .departing_equipment_host(game, &self.context.source, ids)
                    .map(|host| self.reference(game, &host.id))
                    .transpose()?
            };
            if let Some(departing) = departing {
                snapshots.push((self.id, self.source_snapshot(game)?, departing));
            }
        }
        if let Some(subject) = self
            .event_reads
            .entry_subject()
            .filter(|subject| subject.information.is_some())
            && let Some(id) = game.state.ir_objects.id(subject.reference.id.0)
            && ids.iter().any(|candidate| candidate == id)
            && game.object(id)?.zone == "field"
            && game.object(id)?.generation == subject.reference.generation.0
        {
            snapshots.push((
                self.id,
                game.information_snapshot(subject.reference)?,
                subject.reference,
            ));
        }
        // A child can move a suspended parent's source before that parent resumes.
        if let Some(nested) = &self.nested {
            snapshots.extend(nested.parent.source_before_move(game, ids)?);
        }
        Ok(snapshots)
    }

    pub(super) fn seal_source_departure(
        &mut self,
        snapshots: &[(ExecutionId, SourceSnapshot, ObjectRef)],
    ) {
        if let Some(information) = &mut self.source_information {
            let snapshot = snapshots
                .iter()
                .find(|(id, snapshot, _)| {
                    *id == self.id && snapshot.view.object == information.holder
                })
                .map(|(_, snapshot, _)| snapshot.clone());
            information.seal(snapshot);
        }
        for (_, snapshot, _) in snapshots.iter().filter(|(id, _, _)| *id == self.id) {
            self.event_reads
                .seal_entry_subject(snapshot.view.object, snapshot);
        }
        if let Some(nested) = &mut self.nested {
            nested.parent.seal_source_departure(snapshots);
        }
    }

    pub(super) fn restore_source_liveness(&mut self, game: &Game) {
        if let Some(information) = &mut self.source_information
            && game.object(&self.context.source).is_ok_and(|object| {
                object.generation == information.holder.generation.0
                    && object.zone == information.zone
            })
        {
            // Child rollback can restore the exact generation that a tentative move sealed.
            information.departed = None;
        }
        if let Some(nested) = &mut self.nested {
            nested.parent.restore_source_liveness(game);
        }
    }

    pub(super) fn number_information(&self, game: &Game, read: &NumberRead) -> Result<i64> {
        let (object, view, index) = match read {
            NumberRead::Cost { object, view } => (object, view, 0),
            NumberRead::Stats {
                object,
                view,
                property,
            } => (
                object,
                view,
                match property {
                    Stat::Attack => 1,
                    Stat::Life => 2,
                },
            ),
        };
        let current = match object {
            ObjectView::Current { object } => Some(self.object(game, object)?),
            ObjectView::Selected { selection } => Some(self.selected_object(game, *selection)?),
            _ => None,
        };
        if let Some(reference) = current {
            let id = self.object_id(reference)?;
            if game.object(id)?.generation != reference.generation.0 {
                return Err(invalid("stale Current information read"));
            }
            // Original cost does not require the target's unrelated abilities or numeric effects.
            if matches!(object, ObjectView::Selected { .. })
                && *view == CharacteristicView::Original
                && matches!(read, NumberRead::Cost { .. })
            {
                return game.internal_printed_cost(id)?.amount();
            }
            if *view != CharacteristicView::Effective {
                return Err(unsupported("number characteristic view"));
            }
            return match read {
                NumberRead::Cost { .. } => game.internal_effective_cost(id),
                NumberRead::Stats { .. } if !game.object_type(id)?.contains("フォロワー") => {
                    Ok(0)
                }
                NumberRead::Stats { property, .. } if game.object(id)?.zone == "ex" => {
                    game.internal_ex_follower_stat(id, *property)
                }
                NumberRead::Stats { property, .. } => game.internal_numeric_stat(id, *property),
            };
        }
        let snapshot = match object {
            ObjectView::SourceInformation {} => self.source_snapshot(game)?,
            ObjectView::EventSnapshot { .. } | ObjectView::LastKnown { .. } => {
                self.event_number_information(game, object)?
            }
            _ => return Err(unsupported("number information view")),
        };
        let values = match view {
            CharacteristicView::Original => snapshot.original,
            CharacteristicView::Effective => snapshot.effective,
            _ => return Err(unsupported("number characteristic view")),
        };
        values
            .get(index)
            .copied()
            .ok_or_else(|| invalid("missing numeric characteristic"))
    }

    pub(super) fn event_number_information(
        &self,
        game: &Game,
        object: &ObjectView,
    ) -> Result<SourceSnapshot> {
        let expression =
            numbers::subject(object).ok_or_else(|| unsupported("numeric event subject view"))?;
        let subject = self
            .event_reads
            .object()
            .filter(|subject| subject.expression == expression)
            .ok_or_else(|| invalid("numeric read belongs to another event"))?;
        if matches!(object, ObjectView::LastKnown { .. })
            && let Some(id) = game.state.ir_objects.id(subject.reference.id.0)
            && game.state.objects.get(id).is_some_and(|current| {
                current.zone == "field" && current.generation == subject.reference.generation.0
            })
        {
            return game.information_snapshot(subject.reference);
        }
        subject
            .information
            .as_ref()
            .filter(|information| information.view.object == subject.reference)
            .cloned()
            .ok_or_else(|| invalid("missing numeric event information"))
    }

    pub(super) fn damage_source(&self, game: &Game, view: &ObjectView) -> Result<SourceSnapshot> {
        match view {
            ObjectView::SourceInformation {} => self.source_snapshot(game),
            ObjectView::Current { object } => {
                let reference = self.object(game, object)?;
                if game.object(self.object_id(reference)?)?.generation != reference.generation.0 {
                    return Err(invalid("damage source generation is no longer current"));
                }
                game.information_snapshot(reference)
            }
            _ => Err(unsupported("damage source view")),
        }
    }
}

impl SourceInformation {
    pub(super) const fn event_holder(&self) -> ObjectRef {
        self.event_holder
    }

    // A producer can follow a proven move for disclosure without changing rules reads or LKI.
    pub(super) fn disclose_move(&mut self, game: &Game, id: &str, after: ObjectRef) {
        if game.player_knows_object(Viewer::P1, id) && game.player_knows_object(Viewer::P2, id) {
            self.event_holder = after;
            self.publicly_identified = true;
            *self.origin =
                self.origin
                    .as_ref()
                    .clone()
                    .for_followed_source(game, id, after.generation.0);
        }
    }

    pub(super) fn origin(&self) -> &EffectOrigin {
        &self.origin
    }

    pub(super) const fn publicly_identified(&self) -> bool {
        self.publicly_identified
    }

    pub(super) fn departing_equipment_host<'game>(
        &self,
        game: &'game Game,
        source: &str,
        ids: &[String],
    ) -> Option<&'game Object> {
        if self.departed.is_some() || self.zone != "equipment" {
            return None;
        }
        let equipment = game.object(source).ok()?;
        if equipment.zone != "equipment" || equipment.generation != self.holder.generation.0 {
            return None;
        }
        let host = equipment.state.text(ObjectText::EquippedTo)?;
        if !ids.iter().any(|id| id == host) {
            return None;
        }
        game.object(host).ok().filter(|host| host.zone == "field")
    }

    pub(super) fn current(game: &Game, source: RuntimeAbilitySource) -> Result<Self> {
        let snapshot = game.information_snapshot(source.holder)?;
        let id = game
            .state
            .ir_objects
            .id(source.holder.id.0)
            .ok_or_else(|| invalid("missing source identity"))?;
        if snapshot.view.object != source.holder {
            return Err(invalid("foreign source snapshot"));
        }
        Ok(Self {
            binding: source.holder,
            holder: source.holder,
            event_holder: source.holder,
            zone: game.object(id)?.zone.clone(),
            publicly_identified: game.player_knows_object(Viewer::P1, id)
                && game.player_knows_object(Viewer::P2, id),
            departed: None,
            origin: Box::new(
                game.runtime_text_origin(source, &snapshot)?
                    .ok_or_else(|| {
                        crate::EngineFailure::Invariant(
                            "typed source has no bound text origin".into(),
                        )
                    })?
                    .require_owner()?,
            ),
        })
    }

    pub(super) fn follow(
        &mut self,
        game: &Game,
        source: RuntimeAbilitySource,
        after: ObjectRef,
    ) -> Result<()> {
        if source.holder != self.binding || after.id != self.holder.id {
            return Err(crate::EngineFailure::Invariant(
                "source follow lost its original binding".into(),
            ));
        }
        game.information_snapshot(after)?;
        let id = game
            .state
            .ir_objects
            .id(after.id.0)
            .ok_or_else(|| invalid("missing followed source identity"))?;
        self.holder = after;
        self.event_holder = after;
        self.zone.clone_from(&game.object(id)?.zone);
        self.publicly_identified =
            game.player_knows_object(Viewer::P1, id) && game.player_knows_object(Viewer::P2, id);
        self.departed = None;
        // Fusion follows this same physical source; it never rebinds text through a recipient.
        *self.origin =
            self.origin
                .as_ref()
                .clone()
                .for_followed_source(game, id, after.generation.0);
        Ok(())
    }

    pub(super) fn callback_source(
        &mut self,
        source: RuntimeAbilitySource,
    ) -> Result<RuntimeAbilitySource> {
        if source.holder != self.binding {
            return Err(crate::EngineFailure::Invariant(
                "callback lost its original source binding".into(),
            ));
        }
        // A new callback belongs to the physical generation at its own creation.
        self.binding = self.holder;
        Ok(RuntimeAbilitySource {
            holder: self.holder,
            ..source
        })
    }

    pub(super) fn snapshot(
        &self,
        game: &Game,
        source: RuntimeAbilitySource,
    ) -> Result<SourceSnapshot> {
        if source.holder != self.binding {
            return Err(invalid("source information belongs to another ability"));
        }
        if let Some(departed) = &self.departed {
            return Ok(departed.clone());
        }
        let snapshot = game.information_snapshot(self.holder)?;
        let id = game
            .state
            .ir_objects
            .id(self.holder.id.0)
            .ok_or_else(|| invalid("missing source identity"))?;
        if game.object(id)?.zone != self.zone {
            return Err(invalid(
                "source left its reference zone without authority LKI",
            ));
        }
        Ok(snapshot)
    }

    pub(super) fn seal(&mut self, snapshot: Option<SourceSnapshot>) {
        if self.departed.is_none()
            && let Some(snapshot) = snapshot
        {
            self.departed = Some(snapshot);
        }
    }
}

impl SourceSnapshot {
    pub(super) const fn identity(&self) -> Option<&SourceIdentity> {
        self.identity.as_ref()
    }

    pub(super) const fn original_cost(&self) -> i64 {
        self.original[0]
    }

    pub(super) const fn at(mut self, snapshot: SnapshotId) -> Self {
        self.view.snapshot = snapshot;
        self
    }

    pub(super) const fn view(&self) -> RuntimeObjectView {
        self.view
    }
}

impl Game {
    pub(super) fn public_characteristics(
        &self,
        source: &str,
        names: Vec<CardName>,
    ) -> Result<PublicCharacteristics> {
        let card_type = self.object_type(source)?;
        Ok(PublicCharacteristics {
            kind: public_card_kind(card_type),
            token: card_type.contains("トークン"),
            names,
            class: self.face(source)?["card_class"]
                .as_str()
                .map(|value| ClassId(value.into())),
            traits: self
                .card_traits(source)?
                .iter()
                .cloned()
                .map(TraitId)
                .collect(),
        })
    }

    // EX display and Current reads share the existing state semantics; EX stat modifiers
    // are not admitted, and SourceInformation keeps its printed snapshot policy.
    pub(in crate::game) fn internal_ex_follower_stat(
        &self,
        id: impl Locate,
        stat: Stat,
    ) -> Result<i64> {
        let slot = self.locate(id)?;
        let object = self.object(slot)?;
        if object.zone != "ex" || !self.object_type(slot)?.contains("フォロワー") {
            return Err(unsupported("EX stats require EX followers"));
        }
        object
            .state
            .number(match stat {
                Stat::Attack => ObjectNumber::Power,
                Stat::Life => ObjectNumber::Hp,
            })
            .ok_or_else(|| invalid("public EX follower stat"))
    }

    pub(super) fn information_snapshot(&self, reference: ObjectRef) -> Result<SourceSnapshot> {
        let id = self
            .state
            .ir_objects
            .id(reference.id.0)
            .ok_or_else(|| invalid("unregistered source identity"))?;
        let current = self.object(id)?;
        if current.generation != reference.generation.0 {
            return Err(invalid("stale Current information read"));
        }
        let printed = self.face(id)?;
        let cost = self.internal_printed_cost(id)?.amount()?;
        // A non-follower has no attack/life; only a valid view can yield rules-absent zero.
        let (original_attack, original_life, attack, life) =
            if self.object_type(id)?.contains("フォロワー") {
                let power = super::cost::printed_cost(&printed["power"])?;
                let life = super::cost::printed_cost(&printed["hp"])?;
                match current.zone.as_str() {
                    "field" => (
                        power,
                        life,
                        self.internal_numeric_stat(id, Stat::Attack)?,
                        self.internal_numeric_stat(id, Stat::Life)?,
                    ),
                    "hand" | "ex" | "cemetery" | "banish"
                        if matches!(
                            self.object_type(id)?,
                            "フォロワー" | "フォロワー・アドバンス"
                        ) =>
                    {
                        (power, life, power, life)
                    }
                    _ => return Err(unsupported("off-field follower source information")),
                }
            } else {
                (0, 0, 0, 0)
            };
        let original = [cost, original_attack, original_life];
        let effective = [self.internal_effective_cost(id)?, attack, life];
        Ok(SourceSnapshot {
            identity: SourceIdentity::capture(self, reference),
            view: RuntimeObjectView {
                object: reference,
                snapshot: SnapshotId(self.state.ir_epoch.value()),
            },
            original,
            effective,
            zone: current.zone.clone(),
            field_posture: (current.zone == "field").then_some(if current.state.is(Flag::Acted) {
                Posture::Acted
            } else {
                Posture::Standing
            }),
            subject: self.public_characteristics(
                id,
                self.card_names(id)?.into_iter().map(CardName).collect(),
            )?,
            limit_broken: self.is_limit_broken(id, false)?,
            counters: current
                .state
                .counters()
                .map(|counters| {
                    counters
                        .keys()
                        .map(|kind| {
                            self.card_counter(id, &CounterKind(kind.clone()))
                                .map(|count| (kind.clone(), count))
                        })
                        .collect::<Result<_>>()
                })
                .transpose()?
                .unwrap_or_default(),
        })
    }
}

// Continuous effects handle the live provider's posture separately.
pub(super) fn mask_holder_posture(condition: &Expr<Bool>) -> Expr<Bool> {
    let Expr::Compute(operation) = condition else {
        return condition.clone();
    };
    match operation.as_ref() {
        Predicate::PostureEquals {
            left: Expr::Live(read),
            right: Expr::Literal(_),
        } if matches!(read.as_ref(), PostureRead::Posture { object: ObjectView::Current { object } } if matches!(object.as_ref(), ObjectOperand::SourceHolder {})) => {
            Expr::Literal(Bool(true))
        }
        Predicate::And { predicates } => Expr::Compute(Box::new(Predicate::And {
            predicates: predicates.iter().map(mask_holder_posture).collect(),
        })),
        Predicate::Or { predicates } => Expr::Compute(Box::new(Predicate::Or {
            predicates: predicates.iter().map(mask_holder_posture).collect(),
        })),
        Predicate::Not { predicate } => Expr::Compute(Box::new(Predicate::Not {
            predicate: mask_holder_posture(predicate),
        })),
        _ => condition.clone(),
    }
}

#[cfg(all(test, feature = "runner"))]
mod audit;
