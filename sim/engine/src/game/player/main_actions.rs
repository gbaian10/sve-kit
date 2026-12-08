//! Main intents expose parameter domains while shared primitives retain authority.

use super::observation::{CardObservation, EffectSource, seat};
use super::{Input, ObjectHandle, QuestionShape, QuestionToken, SubmissionKind, Viewer};
use crate::game::Numbering;
use crate::game::turn_state::{Flow, TurnPhase};
use crate::game::{Game, other};
use crate::{EngineFailure, Result, invalid};
use alloc::collections::BTreeMap;
use alloc::collections::btree_map::Entry;
use core::fmt;

#[cfg(all(test, feature = "runner"))]
#[path = "../../../tests/selfplay/menu_property.rs"]
mod menu_property;

/// A question-local main-action option, unrelated to authority object identities.
/// This in-process capability has no serialization or wire representation.
#[derive(Clone, PartialEq, Eq)]
pub struct MainIntentId {
    token: QuestionToken,
    source: Option<ObjectHandle>,
    generation: Option<u64>,
    kind: IntentKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum IntentKind {
    Attack,
    EndPhase,
    Play,
    Activate(u64),
    Evolve(u64),
}

impl fmt::Debug for MainIntentId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MainIntentId").finish_non_exhaustive()
    }
}

/// One authorized attack recipient; card capabilities link to the current observation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AttackTarget {
    /// An opposing leader.
    Leader(Viewer),
    /// A currently identifiable opposing field card.
    Card(ObjectHandle),
}

/// Parameters for a selected main intent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MainActionAnswer {
    /// An intent without parameters.
    None,
    /// One recipient from the attack intent's domain.
    Attack(AttackTarget),
}

/// Supported main intents, without complete answer combinations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MainIntentKind {
    /// Begin normal evolution, choosing its form and payment in subsequent questions.
    Evolve {
        /// Authorized frozen wording origin of the intrinsic ability.
        source: Option<EffectSource>,
        /// Authorized field card that owns the printed intrinsic ability.
        holder: Box<CardObservation>,
        /// Printed line of that evolution definition.
        line: u64,
    },
    /// Declare one attack, choosing its target separately.
    Attack {
        /// Authorized attacking card.
        attacker: Box<CardObservation>,
        /// Legal recipients, with the leader first and cards in public field order.
        targets: Vec<AttackTarget>,
    },
    /// Start the existing formal card-play declaration procedure.
    Play {
        /// Authorized card at its current permitted origin.
        card: Box<CardObservation>,
    },
    /// Start one effective activation instance's declaration procedure.
    Activate {
        /// Authorized holder of the effective ability.
        holder: Box<CardObservation>,
        /// Text origin authorized for this actor, when available.
        source: Option<EffectSource>,
        /// Line of the effective definition.
        line: u64,
    },
    /// End the main phase when there is no outstanding attack obligation.
    EndPhase,
}

/// One main-action option, without an expansion of all complete answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MainIntent {
    /// Return this opaque option with the current question token.
    pub id: MainIntentId,
    /// Action and its parameter domain.
    pub kind: MainIntentKind,
}

/// Current intents in public zone order, followed by an optional `EndPhase`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MainActions {
    /// Options for this question's authenticated actor only.
    pub intents: Vec<MainIntent>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MainKind {
    Play,
    Evolve,
    Activate,
    Attack,
    End,
}

impl MainKind {
    pub(crate) const fn of(kind: &MainIntentKind) -> Self {
        match kind {
            MainIntentKind::Play { .. } => Self::Play,
            MainIntentKind::Evolve { .. } => Self::Evolve,
            MainIntentKind::Activate { .. } => Self::Activate,
            MainIntentKind::Attack { .. } => Self::Attack,
            MainIntentKind::EndPhase => Self::End,
        }
    }
}

enum Action {
    Evolve { holder: String, ordinal: u64 },
    Attack { attacker: String, target: String },
    EndPhase,
    Play(String),
    Activate { holder: String, ordinal: u64 },
}

#[derive(Clone, Debug)]
pub(in crate::game) struct ActivationOption {
    pub(in crate::game) ordinal: u64,
    pub(in crate::game) source: Option<EffectSource>,
    pub(in crate::game) line: u64,
}

impl Game {
    pub(super) fn player_main_actions(
        &self,
        actor: Viewer,
        token: QuestionToken,
    ) -> Result<MainActions> {
        let mut intents = Vec::new();
        for kind in [
            MainKind::Attack,
            MainKind::Play,
            MainKind::Activate,
            MainKind::Evolve,
            MainKind::End,
        ] {
            self.append_main_intents(actor, token, kind, false, &mut intents)?;
        }
        Ok(MainActions { intents })
    }

    pub(super) fn append_main_intents(
        &self,
        actor: Viewer,
        token: QuestionToken,
        kind: MainKind,
        first: bool,
        intents: &mut Vec<MainIntent>,
    ) -> Result<()> {
        match kind {
            MainKind::Play => self.main_play_intents(actor, token, first, intents),
            MainKind::Activate => self.main_activation_intents(actor, token, first, intents),
            MainKind::Evolve => self.main_evolution_intents(actor, token, first, intents),
            MainKind::Attack => self.main_attack_intents(actor, token, first, intents),
            MainKind::End => {
                if !self.attack_required()? {
                    intents.push(MainIntent {
                        id: MainIntentId {
                            token,
                            source: None,
                            generation: None,
                            kind: IntentKind::EndPhase,
                        },
                        kind: MainIntentKind::EndPhase,
                    });
                }
                Ok(())
            }
        }
    }

    fn main_play_intents(
        &self,
        actor: Viewer,
        token: QuestionToken,
        first: bool,
        intents: &mut Vec<MainIntent>,
    ) -> Result<()> {
        for zone in ["hand", "ex", "cemetery", "banish"] {
            for id in self.zone_ids(seat(actor), zone) {
                if !self.player_knows_object(actor, id)
                    || !self.main_card_declaration_available(id, actor.player())?
                {
                    continue;
                }
                let card = self.main_object(actor, id)?;
                intents.push(MainIntent {
                    id: MainIntentId {
                        token,
                        source: Some(card.handle.clone()),
                        generation: Some(self.intent_generation(id)?),
                        kind: IntentKind::Play,
                    },
                    kind: MainIntentKind::Play {
                        card: Box::new(card),
                    },
                });
                if first {
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    fn main_activation_intents(
        &self,
        actor: Viewer,
        token: QuestionToken,
        first: bool,
        intents: &mut Vec<MainIntent>,
    ) -> Result<()> {
        for zone in ["field", "hand", "ex", "cemetery"] {
            for id in self.zone_ids(seat(actor), zone) {
                if !self.player_knows_object(actor, id) {
                    continue;
                }
                for option in self.main_activation_options(id, actor, first)? {
                    let holder = self.main_object(actor, id)?;
                    intents.push(MainIntent {
                        id: MainIntentId {
                            token,
                            source: Some(holder.handle.clone()),
                            generation: Some(self.intent_generation(id)?),
                            kind: IntentKind::Activate(option.ordinal),
                        },
                        kind: MainIntentKind::Activate {
                            holder: Box::new(holder),
                            source: option.source,
                            line: option.line,
                        },
                    });
                    if first {
                        return Ok(());
                    }
                }
            }
        }
        Ok(())
    }

    fn main_attack_intents(
        &self,
        actor: Viewer,
        token: QuestionToken,
        first: bool,
        intents: &mut Vec<MainIntent>,
    ) -> Result<()> {
        let opponent = if actor == Viewer::P1 {
            Viewer::P2
        } else {
            Viewer::P1
        };
        let leader = format!("{}.leader", other(seat(actor)));
        let mut target_handles = BTreeMap::new();
        for id in self.zone_ids(seat(actor), "field") {
            if !self.object_type(id)?.contains("フォロワー") {
                continue;
            }
            let Some(mut attack) = self.attack_check(id)? else {
                continue;
            };
            let mut targets = Vec::new();
            if attack.allows(&leader, None)? {
                targets.push(AttackTarget::Leader(opponent));
            }
            for target in self.zone_ids(seat(opponent), "field") {
                if attack.allows(target, None)? {
                    let handle = match target_handles.entry(target) {
                        Entry::Occupied(entry) => entry.into_mut(),
                        Entry::Vacant(entry) => {
                            entry.insert(self.main_object(actor, target)?.handle)
                        }
                    };
                    targets.push(AttackTarget::Card(handle.clone()));
                }
            }
            if !targets.is_empty() {
                let attacker = self.main_object(actor, id)?;
                intents.push(MainIntent {
                    id: MainIntentId {
                        token,
                        source: Some(attacker.handle.clone()),
                        generation: Some(self.intent_generation(id)?),
                        kind: IntentKind::Attack,
                    },
                    kind: MainIntentKind::Attack {
                        attacker: Box::new(attacker),
                        targets,
                    },
                });
                if first {
                    break;
                }
            }
        }
        Ok(())
    }

    fn main_evolution_intents(
        &self,
        actor: Viewer,
        token: QuestionToken,
        first: bool,
        intents: &mut Vec<MainIntent>,
    ) -> Result<()> {
        for id in self.zone_ids(seat(actor), "field") {
            for option in self.main_evolution_options(id, actor, first)? {
                let holder = self.main_object(actor, id)?;
                intents.push(MainIntent {
                    id: MainIntentId {
                        token,
                        source: Some(holder.handle.clone()),
                        generation: Some(self.intent_generation(id)?),
                        kind: IntentKind::Evolve(option.ordinal),
                    },
                    kind: MainIntentKind::Evolve {
                        source: option.source,
                        holder: Box::new(holder),
                        line: option.line,
                    },
                });
                if first {
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    // The root choices must still bind to the real stop. Later choices only identify
    // movements within this deal, including when a known handle survives a zone change.
    fn intent_generation(&self, holder: &str) -> Result<u64> {
        let generation = self.object(holder)?.generation;
        let Some(deal) = self
            .replay
            .deal
            .as_ref()
            .filter(|deal| deal.epoch != self.player_epoch)
        else {
            return Ok(generation);
        };
        generation
            .checked_sub(deal.generations.get(holder).copied().unwrap_or_default())
            .ok_or_else(|| invalid("object generation precedes its deal"))
    }

    pub(in crate::game) fn main_object(&self, actor: Viewer, id: &str) -> Result<CardObservation> {
        self.observed_card(actor, id)
    }

    fn main_action(
        &self,
        actor: Viewer,
        intent: &MainIntent,
        answer: MainActionAnswer,
    ) -> Result<Option<Action>> {
        match (&intent.kind, answer) {
            (MainIntentKind::Evolve { holder, .. }, MainActionAnswer::None) => {
                let IntentKind::Evolve(ordinal) = intent.id.kind else {
                    return Err(invalid("evolution intent identity"));
                };
                Ok(Some(Action::Evolve {
                    holder: self.resolve_player_object(actor, &holder.handle)?.into(),
                    ordinal,
                }))
            }
            (MainIntentKind::EndPhase, MainActionAnswer::None) => {
                Ok((!self.attack_required()?).then_some(Action::EndPhase))
            }
            (MainIntentKind::Attack { attacker, targets }, MainActionAnswer::Attack(target))
                if targets.contains(&target) =>
            {
                let attacker = self
                    .resolve_player_object(actor, &attacker.handle)?
                    .to_owned();
                let target = match target {
                    AttackTarget::Leader(viewer) => format!("{}.leader", seat(viewer)),
                    AttackTarget::Card(handle) => {
                        self.resolve_player_object(actor, &handle)?.to_owned()
                    }
                };
                Ok(self
                    .can_attack(&attacker, &target)?
                    .then_some(Action::Attack { attacker, target }))
            }
            (MainIntentKind::Play { card }, MainActionAnswer::None) => Ok(Some(Action::Play(
                self.resolve_player_object(actor, &card.handle)?.to_owned(),
            ))),
            (MainIntentKind::Activate { holder, .. }, MainActionAnswer::None) => {
                let IntentKind::Activate(ordinal) = intent.id.kind else {
                    return Ok(None);
                };
                Ok(Some(Action::Activate {
                    holder: self
                        .resolve_player_object(actor, &holder.handle)?
                        .to_owned(),
                    ordinal,
                }))
            }
            _ => Ok(None),
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "One submission owns intent validation, execution and rollback."
    )]
    pub(super) fn submit_player_main_action(
        &mut self,
        actor: Viewer,
        token: QuestionToken,
        intent: &MainIntentId,
        answer: MainActionAnswer,
        inputs: &super::InputCache,
        selected_main: Option<&MainIntent>,
    ) -> SubmissionKind {
        if self.player_fault.is_some() {
            return SubmissionKind::EngineFault;
        }
        let input;
        let selected = if let Some(selected) = selected_main {
            if self.replay.deal.is_none()
                || selected.id != *intent
                || selected.id.token != token
                || self.main_question_token() != token
                || seat(actor) != self.active()
            {
                return SubmissionKind::Rejected;
            }
            selected
        } else {
            input = inputs.inspect(self, actor);
            let Input::Question(question) = input.as_ref() else {
                return if matches!(input.as_ref(), Input::EngineFault) {
                    SubmissionKind::EngineFault
                } else {
                    SubmissionKind::Rejected
                };
            };
            if question.actor != actor || question.token != token {
                return SubmissionKind::Rejected;
            }
            let QuestionShape::ActionWindow(actions) = &question.shape else {
                return SubmissionKind::Rejected;
            };
            let Some(selected) = actions
                .intents
                .iter()
                .find(|candidate| &candidate.id == intent)
            else {
                return SubmissionKind::Rejected;
            };
            selected
        };
        if !matches!(self.state.flow, Flow::Main { .. })
            || self.state.turn.phase() != Some(TurnPhase::Main)
        {
            return SubmissionKind::Rejected;
        }
        let action = match self.main_action(actor, selected, answer) {
            Ok(Some(action)) => action,
            Ok(None) | Err(EngineFailure::Invalid(_)) => return SubmissionKind::Rejected,
            Err(error) => {
                self.player_fault = Some(error);
                return SubmissionKind::EngineFault;
            }
        };
        if let Err(error) = self.check_internal_rule_input() {
            self.player_fault = Some(error);
            return SubmissionKind::EngineFault;
        }
        let Some(next) = self.player_epoch.checked_add(1) else {
            self.player_fault = Some(invalid("player input epoch exhausted"));
            return SubmissionKind::EngineFault;
        };
        let before = self.clone();
        let published = self.published_knowledge();
        if matches!(action, Action::Play(_) | Action::Activate { .. }) {
            self.stop_inputs = inputs.stop();
        }
        self.node = self.rule_node("player-rule-");
        self.state.advance(Numbering::Decision);
        let mut declared = false;
        let result = match action {
            Action::Evolve { holder, ordinal } => self
                .begin_main_evolution(&holder, ordinal, actor)
                .map(|accepted| accepted.then_some(SubmissionKind::Applied)),
            Action::Attack { attacker, target } => self
                .apply_attack(&attacker, &target, None)
                .map(|accepted| accepted.then_some(SubmissionKind::Applied)),
            Action::EndPhase => self.start_end().map(|()| Some(SubmissionKind::Applied)),
            Action::Play(holder) => self
                .play_main_card(&holder, actor.player(), &mut declared)
                .map(|_play| Some(SubmissionKind::Applied)),
            Action::Activate { holder, ordinal } => self
                .activate_main_option(&holder, ordinal, actor, &mut declared)
                .map(|_play| Some(SubmissionKind::Applied)),
        };
        self.stop_inputs = super::StopInputs::default();
        let kind = match result {
            Ok(Some(applied)) => applied,
            Ok(None) => {
                *self = before;
                return SubmissionKind::Rejected;
            }
            Err(EngineFailure::IllegalPlay(_)) if declared => {
                if let Err(error) = self.restore_player_state(before, &published) {
                    self.player_fault = Some(error);
                    SubmissionKind::EngineFault
                } else {
                    SubmissionKind::Reverted
                }
            }
            Err(error) => {
                self.player_fault = Some(match self.restore_player_state(before, &published) {
                    Ok(()) => error,
                    Err(restore) => restore,
                });
                self.player_epoch = next;
                return SubmissionKind::EngineFault;
            }
        };
        self.player_epoch = next;
        self.advance_player_input_cached(inputs.enabled());
        if self.player_fault.is_some() {
            SubmissionKind::EngineFault
        } else {
            kind
        }
    }
}
