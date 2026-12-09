use super::journal::{EventGroup, index};
use super::{
    ActionDetails, ActionEvent, ActionKind, EventCard, EventError, EventKind, EventLocation,
    EventSubject, MovementBefore, MovementMethod, NumberFacet, Viewer,
};
use crate::game::Game;
use crate::game::player::observation::{seat, viewer, zone, zone_positions_visible};
use crate::game::rule_event::{EventCause, NumberChange, ResourceChange, RuleEvent};
use crate::ir::EvolutionState;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::sync::Arc;

type Projected = Result<Option<EventKind>, EventError>;

pub(super) const fn action(kind: ActionKind) -> ActionEvent {
    ActionEvent {
        kind,
        player: None,
        subjects: Vec::new(),
        source: None,
        numbers: Vec::new(),
        name: None,
        face_up: None,
        details: None,
    }
}

impl Game {
    pub(in crate::game) fn event_card(
        &self,
        perspective: Viewer,
        id: &str,
        memory: bool,
    ) -> Result<Option<EventCard>, EventError> {
        let known = self.player_knows_object(perspective, id);
        if !known && !memory {
            return Ok(None);
        }
        let handle = if known {
            Some(
                self.state
                    .knowledge
                    .get(seat(perspective))
                    .and_then(|knowledge| knowledge.handle(&self.state.objects, id))
                    .ok_or(EventError::ProjectionGap)?,
            )
        } else {
            None
        };
        let mut properties = self
            .observed_card_properties(perspective, id)
            .map_err(|_authority_error| EventError::ProjectionGap)?;
        if !known {
            properties.state = None;
        }
        Ok(Some(EventCard { handle, properties }))
    }

    pub(in crate::game) fn player_event_subject(
        &self,
        perspective: Viewer,
        id: &str,
    ) -> Result<Option<EventSubject>, EventError> {
        if let Some(seat) = id.strip_suffix(".leader") {
            return viewer(seat)
                .map(EventSubject::Leader)
                .map(Some)
                .map_err(|_authority_error| EventError::ProjectionGap);
        }
        self.event_card(perspective, id, false)
            .map(|card| card.map(|card| EventSubject::Card(Box::new(card))))
    }

    fn event_location(&self, perspective: Viewer, id: &str) -> Result<EventLocation, EventError> {
        let object = self
            .object(id)
            .map_err(|_authority_error| EventError::ProjectionGap)?;
        let player =
            viewer(&object.controller).map_err(|_authority_error| EventError::ProjectionGap)?;
        let kind = if object.zone == "void" {
            None
        } else {
            Some(zone(&object.zone).map_err(|_authority_error| EventError::ProjectionGap)?)
        };
        let card = self.event_card(perspective, id, false)?;
        let position =
            if card.is_some() && zone_positions_visible(&object.zone, perspective == player) {
                self.object_position(id)
                    .map_err(|_authority_error| EventError::ProjectionGap)?
            } else {
                None
            };
        Ok(EventLocation {
            player,
            zone: kind,
            position,
            card,
        })
    }

    pub(in crate::game) fn player_movement_before(&self, ids: &[String]) -> MovementBefore {
        let mut cards = BTreeMap::new();
        let mut generations = BTreeMap::new();
        if self.player_events.active() {
            for id in ids {
                if let Ok(object) = self.object(id) {
                    generations.insert(id.clone(), object.generation);
                }
                cards.insert(
                    id.clone(),
                    [Viewer::P1, Viewer::P2]
                        .map(|perspective| self.event_location(perspective, id).ok()),
                );
            }
        }
        MovementBefore {
            start: self.player_events.pending.len(),
            cards,
            generations,
        }
    }

    pub(in crate::game) fn player_movement_after(&mut self, before: MovementBefore) {
        if !self.player_events.active() {
            return;
        }
        let MovementBefore {
            start,
            cards,
            generations,
        } = before;
        let endpoints = cards
            .keys()
            .map(|id| {
                (
                    id.clone(),
                    [Viewer::P1, Viewer::P2]
                        .map(|perspective| self.event_location(perspective, id)),
                )
            })
            .collect::<BTreeMap<_, _>>();
        for entry in self
            .player_events
            .pending
            .iter_mut()
            .skip(start)
            .filter(|entry| !entry.sealed)
        {
            let Some(id) = &entry.object else {
                continue;
            };
            entry.before_generation = generations.get(id).copied();
            for perspective in [Viewer::P1, Viewer::P2] {
                let slot = index(perspective);
                let projected = (|| {
                    let old = cards
                        .get(id)
                        .and_then(|views| views.get(slot))
                        .and_then(Option::as_ref)
                        .ok_or(EventError::ProjectionGap)?
                        .clone();
                    let new = endpoints
                        .get(id)
                        .and_then(|views| views.get(slot))
                        .ok_or(EventError::ProjectionGap)?
                        .clone()?;
                    if old.player == new.player
                        && old.zone == new.zone
                        && old.card.is_none()
                        && new.card.is_none()
                    {
                        return Ok(None);
                    }
                    Ok(Some(EventKind::Movement {
                        method: MovementMethod::Procedure,
                        before: Box::new(old),
                        after: Box::new(new),
                    }))
                })();
                if let Some(view) = entry.views.get_mut(slot) {
                    *view = projected;
                }
            }
            entry.sealed = true;
        }
    }

    pub(in crate::game) fn player_movement_method(
        &mut self,
        start: usize,
        ids: &[String],
        method: MovementMethod,
    ) {
        let mut marked = BTreeSet::new();
        for entry in self.player_events.pending.iter_mut().skip(start) {
            if entry
                .views
                .iter()
                .any(|view| matches!(view, Ok(Some(EventKind::Movement { .. }))))
                && entry
                    .object
                    .as_ref()
                    .is_some_and(|id| ids.contains(id) && marked.insert(id.clone()))
            {
                for view in &mut entry.views {
                    if let Ok(Some(EventKind::Movement {
                        method: recorded, ..
                    })) = view
                    {
                        *recorded = method;
                    }
                }
            }
        }
    }

    pub(in crate::game) fn player_movement_private_hand(&mut self, start: usize, ids: &[String]) {
        let endpoints = ids
            .iter()
            .map(|id| {
                (
                    id.clone(),
                    [Viewer::P1, Viewer::P2].map(|viewer| self.event_location(viewer, id)),
                )
            })
            .collect::<BTreeMap<_, _>>();
        for entry in self.player_events.pending.iter_mut().skip(start) {
            let Some(views) = entry.object.as_ref().and_then(|id| endpoints.get(id)) else {
                continue;
            };
            for (slot, view) in entry.views.iter_mut().enumerate() {
                if let Ok(Some(EventKind::Movement { after, .. })) = view
                    && after.zone == Some(super::super::observation::ObservedZone::Hand)
                {
                    match views.get(slot) {
                        Some(Ok(current)) => **after = current.clone(),
                        _ => *view = Err(EventError::ProjectionGap),
                    }
                }
            }
        }
    }

    pub(in crate::game) fn record_player_opening(&mut self, seat: &str, redrawn: Option<i64>) {
        if !self.player_events.active() {
            return;
        }
        let view = viewer(seat)
            .map(|player| {
                let mut event = action(if redrawn.is_some() {
                    ActionKind::Mulligan
                } else {
                    ActionKind::GameStart
                });
                event.player = Some(player);
                if let Some(amount) = redrawn {
                    event.numbers.push(NumberFacet {
                        stat: None,
                        before: None,
                        after: None,
                        amount,
                    });
                }
                Some(EventKind::Action(event))
            })
            .map_err(|_authority_error| EventError::ProjectionGap);
        self.record_player_fact_views([view.clone(), view], &EventCause::rule("opening"), None);
    }

    pub(in crate::game) fn record_player_opening_reveal(&mut self, ids: &[String]) {
        if !self.player_events.active() {
            return;
        }
        let player_batch = self.player_event_mark();
        for id in ids {
            let views = [Viewer::P1, Viewer::P2].map(|viewer| {
                let mut result = action(ActionKind::Reveal);
                result.face_up = Some(true);
                result.subjects.push(self.player_event_subject(viewer, id)?);
                Ok(Some(EventKind::Action(result)))
            });
            self.record_player_fact_views(views, &EventCause::rule("14.4"), None);
        }
        self.seal_player_event_batch(player_batch);
    }

    pub(in crate::game) const fn player_event_mark(&self) -> usize {
        self.player_events.pending.len()
    }

    /// A rule step or a payment changed a public resource of `seat`: both viewers learn the
    /// same values, and an unchanged resource is no result.
    pub(in crate::game) fn record_player_resource(
        &mut self,
        seat: &str,
        name: &str,
        before: i64,
        after: i64,
        cause: &EventCause,
    ) {
        if !self.player_events.active() || before == after {
            return;
        }
        let view = viewer(seat)
            .map(|player| {
                let mut result = action(ActionKind::Resource);
                result.player = Some(player);
                result.name = Some(name.into());
                result.numbers.push(NumberFacet {
                    stat: None,
                    before: Some(before),
                    after: Some(after),
                    amount: after.saturating_sub(before),
                });
                Some(EventKind::Action(result))
            })
            .map_err(|_authority_error| EventError::ProjectionGap);
        self.record_player_fact_views([view.clone(), view], cause, None);
    }

    pub(in crate::game) fn player_event_memory(
        &self,
        perspective: Viewer,
        id: &str,
        generation: u64,
    ) -> Option<EventSubject> {
        for entry in self
            .player_events
            .pending
            .iter()
            .rev()
            .filter(|entry| entry.object.as_deref() == Some(id))
        {
            let Some(Ok(Some(kind))) = entry.views.get(index(perspective)) else {
                continue;
            };
            let card = match kind {
                EventKind::Movement { before, after, .. }
                    if entry.before_generation == Some(generation) =>
                {
                    before.card.as_ref().or_else(|| {
                        (entry.generation == Some(generation))
                            .then_some(after.card.as_ref())
                            .flatten()
                    })
                }
                EventKind::Movement { after, .. } if entry.generation == Some(generation) => {
                    after.card.as_ref()
                }
                EventKind::Action(action) if entry.generation == Some(generation) => action
                    .subjects
                    .first()
                    .and_then(Option::as_ref)
                    .and_then(|subject| match subject {
                        EventSubject::Card(card) => Some(card.as_ref()),
                        EventSubject::Leader(_) => None,
                    }),
                EventKind::Movement { .. }
                | EventKind::Action(_)
                | EventKind::Phase(_)
                | EventKind::TurnStarted(_)
                | EventKind::Result { .. } => None,
            };
            if let Some(card) = card {
                let mut memory = card.clone();
                memory.handle = None;
                return Some(EventSubject::Card(Box::new(memory)));
            }
        }
        None
    }

    pub(in crate::game) fn player_subject_before(
        &self,
        id: &str,
    ) -> [Result<Option<EventSubject>, EventError>; 2] {
        if !self.player_events.active() {
            return [Ok(None), Ok(None)];
        }
        [Viewer::P1, Viewer::P2].map(|viewer| self.player_event_subject(viewer, id))
    }

    pub(in crate::game) fn player_step_actor(&mut self, step: &str, actor: &str) {
        let actor = viewer(actor).map_err(|_authority_error| EventError::ProjectionGap);
        if let Some(entry) = self
            .player_events
            .pending
            .iter_mut()
            .find(|entry| entry.step.as_deref() == Some(step))
        {
            for view in &mut entry.views {
                match (view, &actor) {
                    (Ok(Some(EventKind::Action(action))), Ok(actor)) => {
                        action.player = Some(*actor);
                    }
                    (view, Err(error)) => *view = Err(*error),
                    _ => {}
                }
            }
        }
    }

    pub(in crate::game) fn player_reveal_link_only(&mut self, step: &str, controller: &str) {
        if let Some(entry) = self
            .player_events
            .pending
            .last_mut()
            .filter(|entry| entry.step.as_deref() == Some(step))
        {
            for (perspective, view) in [Viewer::P1, Viewer::P2].into_iter().zip(&mut entry.views) {
                if seat(perspective) != controller
                    && let Ok(Some(EventKind::Action(action))) = view
                    && let [Some(EventSubject::Card(card))] = action.subjects.as_mut_slice()
                {
                    // A different viewer's prior knowledge cannot identify the private choice.
                    card.handle = None;
                    card.properties.state = None;
                }
            }
        }
    }

    pub(in crate::game) fn player_source_before(
        &self,
        id: &str,
        generation: Option<u64>,
    ) -> [Result<Option<EventSubject>, EventError>; 2] {
        if !self.player_events.active() {
            return [Ok(None), Ok(None)];
        }
        [Viewer::P1, Viewer::P2].map(|perspective| {
            let Some(generation) = generation else {
                return Ok(None);
            };
            let object = self
                .object(id)
                .map_err(|_authority_error| EventError::ProjectionGap)?;
            if object.generation != generation {
                return Ok(self.player_event_memory(perspective, id, generation));
            }
            if matches!(
                object.zone.as_str(),
                "deck" | "hand" | "evolve_deck" | "void"
            ) {
                return Ok(None);
            }
            self.player_event_subject(perspective, id)
        })
    }

    pub(in crate::game) fn player_source_after(
        &mut self,
        step: &str,
        subjects: [Result<Option<EventSubject>, EventError>; 2],
    ) {
        if let Some(entry) = self
            .player_events
            .pending
            .iter_mut()
            .find(|entry| entry.step.as_deref() == Some(step))
        {
            for (view, subject) in entry.views.iter_mut().zip(subjects) {
                match (view, subject) {
                    (Ok(Some(EventKind::Action(action))), Ok(subject)) => {
                        if let Some(slot) = action.subjects.first_mut() {
                            *slot = subject;
                        }
                    }
                    (view, Err(error)) => *view = Err(error),
                    _ => {}
                }
            }
        }
    }

    pub(in crate::game) fn player_subject_after(
        &mut self,
        step: &str,
        subjects: [Result<Option<EventSubject>, EventError>; 2],
    ) {
        if let Some(entry) = self
            .player_events
            .pending
            .iter_mut()
            .find(|entry| entry.step.as_deref() == Some(step))
        {
            for (view, subject) in entry.views.iter_mut().zip(subjects) {
                match (view, subject) {
                    (Ok(Some(EventKind::Action(action))), Ok(subject)) => {
                        action.subjects = vec![subject];
                    }
                    (view, Err(error)) => *view = Err(error),
                    _ => {}
                }
            }
        }
    }

    pub(in crate::game) fn enrich_player_step(
        &mut self,
        step: &str,
        kind: Option<ActionKind>,
        details: &ActionDetails,
        numbers: &[NumberFacet],
    ) {
        if !self.player_events.active() {
            return;
        }
        let mut found = false;
        for entry in &mut self.player_events.pending {
            if entry.step.as_deref() == Some(step) {
                found = true;
                for view in &mut entry.views {
                    match view {
                        Ok(Some(EventKind::Action(action))) => {
                            if let Some(kind) = kind {
                                action.kind = kind;
                            }
                            action.details = Some(details.clone());
                            action.numbers.extend(numbers.iter().copied());
                        }
                        Ok(None) | Err(_) => {}
                        Ok(Some(_)) => *view = Err(EventError::ProjectionGap),
                    }
                }
            }
        }
        if !found {
            self.record_player_fact_views(
                [
                    Err(EventError::ProjectionGap),
                    Err(EventError::ProjectionGap),
                ],
                &EventCause::None,
                None,
            );
        }
    }

    pub(in crate::game) fn omit_player_step(&mut self, step: &str) {
        if let Some(entry) = self
            .player_events
            .pending
            .iter_mut()
            .find(|entry| entry.step.as_deref() == Some(step))
        {
            entry.views = [Ok(None), Ok(None)];
        }
    }

    pub(in crate::game) fn record_player_step(
        &mut self,
        event: &RuleEvent<'_>,
        step: &Arc<str>,
        cause: &EventCause,
        group: u64,
    ) {
        if !self.player_events.active() {
            return;
        }
        // The movement event carries the draw or discard method.
        if matches!(event, RuleEvent::Draw { .. } | RuleEvent::Discard { .. }) {
            return;
        }
        let movement = matches!(event, RuleEvent::Move { .. } | RuleEvent::Enter { .. });
        let views = if movement {
            [Ok(None), Ok(None)]
        } else {
            [Viewer::P1, Viewer::P2]
                .map(|perspective| self.project_player_step(perspective, event, cause))
        };
        let object = event.object();
        self.player_events.push(
            views,
            Some(Arc::clone(step)),
            cause,
            EventGroup::Step(group),
            object.map(str::to_owned),
            !movement,
        );
        let generation = object
            .and_then(|id| self.state.objects.get(id))
            .map(|object| object.generation);
        if let Some(entry) = self.player_events.pending.last_mut() {
            entry.generation = generation;
        }
    }

    fn control_details(&self, id: &str, from: &str, to: &str) -> Result<ActionDetails, EventError> {
        let owner = self
            .object(id)
            .map_err(|_authority_error| EventError::ProjectionGap)?
            .owner
            .as_str();
        Ok(ActionDetails::Control {
            owner: event_viewer(owner)?,
            before: event_viewer(from)?,
            after: event_viewer(to)?,
        })
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Projection keeps each event's authorized subjects and data together."
    )]
    fn project_player_step(
        &self,
        perspective: Viewer,
        event: &RuleEvent<'_>,
        cause: &EventCause,
    ) -> Projected {
        let subject = |id| self.player_event_subject(perspective, id);
        let with_subjects = |kind, subjects| ActionEvent {
            subjects,
            ..action(kind)
        };
        let result = match *event {
            RuleEvent::Move { .. }
            | RuleEvent::Enter { .. }
            | RuleEvent::Draw { .. }
            | RuleEvent::Discard { .. } => return Ok(None),
            RuleEvent::Result { player, won, .. } => {
                let player = event_viewer(player)?;
                return Ok(Some(EventKind::Result {
                    winner: won.then_some(player),
                    loser: (!won).then_some(player),
                    rule: cause.rule_number().map(|rule| format!("rule-{rule}")),
                }));
            }
            RuleEvent::Play { object } => with_subjects(ActionKind::Play, vec![subject(object)?]),
            RuleEvent::Resolve { .. } => with_subjects(ActionKind::Resolve, vec![None]),
            RuleEvent::Damage { target, change, .. } => ActionEvent {
                numbers: vec![number_change(change)],
                ..with_subjects(ActionKind::Damage, vec![None, subject(target)?])
            },
            RuleEvent::Posture { object, acted } => with_subjects(
                if acted {
                    ActionKind::Act
                } else {
                    ActionKind::Stand
                },
                vec![subject(object)?],
            ),
            RuleEvent::Reveal { object, to, .. } => {
                if to != "all" && to != seat(perspective) {
                    return Ok(None);
                }
                let card = self
                    .event_card(perspective, object, true)?
                    .map(|card| EventSubject::Card(Box::new(card)));
                with_subjects(ActionKind::Reveal, vec![card])
            }
            RuleEvent::Facing { object, face_up } => ActionEvent {
                face_up: Some(face_up),
                ..with_subjects(ActionKind::Facing, vec![subject(object)?])
            },
            RuleEvent::Attack { attacker, target } => with_subjects(
                ActionKind::Attack,
                vec![subject(attacker)?, subject(target)?],
            ),
            RuleEvent::Destroy { object, source } | RuleEvent::Banish { object, source } => {
                let target = subject(object)?;
                let subjects = if source.is_some() {
                    vec![target, None]
                } else {
                    vec![target]
                };
                let kind = if matches!(event, RuleEvent::Destroy { .. }) {
                    ActionKind::Destroy
                } else {
                    ActionKind::Banish
                };
                with_subjects(kind, subjects)
            }
            RuleEvent::Replacement { object, .. } => {
                with_subjects(ActionKind::Replacement, vec![subject(object)?])
            }
            RuleEvent::Erase { object } => with_subjects(ActionKind::Erase, vec![subject(object)?]),
            RuleEvent::Equip { object, equipment } => with_subjects(
                ActionKind::Equip,
                vec![subject(object)?, subject(equipment)?],
            ),
            RuleEvent::LimitBreak {
                object,
                material,
                final_break,
            } => with_subjects(
                if final_break {
                    ActionKind::FinalLimitBreak
                } else {
                    ActionKind::LimitBreak
                },
                vec![subject(object)?, subject(material)?],
            ),
            RuleEvent::Evolve { object, with } => ActionEvent {
                details: Some(ActionDetails::Evolution(EvolutionState::Evolved)),
                ..with_subjects(ActionKind::Evolve, vec![subject(object)?, subject(with)?])
            },
            RuleEvent::SuperEvolve { object } => ActionEvent {
                details: Some(ActionDetails::Evolution(EvolutionState::SuperEvolved)),
                ..with_subjects(ActionKind::Evolve, vec![subject(object)?])
            },
            RuleEvent::Counter {
                object,
                name,
                change,
            } => ActionEvent {
                numbers: vec![NumberFacet {
                    stat: None,
                    before: i64::try_from(change.before).ok(),
                    after: i64::try_from(change.after).ok(),
                    amount: change.amount,
                }],
                name: Some(name.into()),
                ..with_subjects(ActionKind::Counter, vec![subject(object)?])
            },
            RuleEvent::Resource {
                player,
                kind,
                change,
            } => ActionEvent {
                player: Some(event_viewer(player)?),
                numbers: vec![number_change(change)],
                name: Some(kind.name().into()),
                ..with_subjects(
                    ActionKind::Resource,
                    match kind {
                        ResourceChange::Pp => Vec::new(),
                        ResourceChange::MaximumPp { .. } | ResourceChange::Ep { .. } => vec![None],
                    },
                )
            },
            RuleEvent::Dice {
                player,
                result: value,
            } => ActionEvent {
                player: Some(event_viewer(player)?),
                numbers: i64::try_from(value)
                    .ok()
                    .into_iter()
                    .map(|amount| NumberFacet {
                        stat: None,
                        before: None,
                        after: None,
                        amount,
                    })
                    .collect(),
                ..action(ActionKind::Dice)
            },
            RuleEvent::SkipTurn { player, extra } => ActionEvent {
                player: Some(event_viewer(player)?),
                details: Some(ActionDetails::TurnSkipped { extra }),
                ..action(ActionKind::TurnSkipped)
            },
            RuleEvent::Control { object, from, to } => ActionEvent {
                details: Some(self.control_details(object, from, to)?),
                ..with_subjects(ActionKind::Control, vec![subject(object)?])
            },
        };
        Ok(Some(EventKind::Action(result)))
    }
}

fn event_viewer(seat: &str) -> Result<Viewer, EventError> {
    viewer(seat).map_err(|_authority_error| EventError::ProjectionGap)
}

const fn number_change(change: NumberChange) -> NumberFacet {
    NumberFacet {
        stat: None,
        before: Some(change.before),
        after: Some(change.after),
        amount: change.amount,
    }
}
