//! Trusted deck input and capability-based answers for the existing opening rules.

use super::observation::{CardObservation, seat};
use super::pipeline::viewer_for_seat;
use super::{
    ObjectHandle, Question, QuestionPurpose, QuestionShape, QuestionToken, StrictStartError,
    SubmissionKind, Viewer,
};
use crate::catalog::SelectedEffects;
use crate::game::Game;
use crate::game::{Seat, turn_state::OpeningStage};
use crate::{EngineFailure, Result, invalid};
use alloc::collections::BTreeSet;
use core::result;
use serde_json::{Value, json};

/// Construction basis already checked by the host against the snapshot's construction index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeckConstruction {
    /// Class construction, with the snapshot's printed class value.
    Class(String),
    /// Title construction, with a registered engine title code.
    Title(String),
}

/// A trusted host's validated deck, containing snapshot printing references, never card facts.
/// Tournament construction, leader eligibility and restrictions belong to the host validator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerDeck {
    /// Validated construction basis.
    pub construction: DeckConstruction,
    /// One snapshot printing reference per physical main-deck card.
    pub main: Vec<String>,
    /// One snapshot printing reference per physical evolve-deck card.
    pub evolve: Vec<String>,
}

/// Only the current seat receives opening candidates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpeningQuestion {
    /// Choose one eligible Start Amulet; the other seat cannot see the candidates.
    StartAmulet(Vec<CardObservation>),
    /// The designated chooser selects which seat plays first.
    FirstPlayer,
    /// Keep the hand, or return all of these cards in an explicit bottom order.
    Mulligan(Vec<CardObservation>),
}

/// Answers to the strictly serial opening procedure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpeningAnswer {
    /// Place this eligible Start Amulet face down.
    StartAmulet(ObjectHandle),
    /// Select the first player.
    FirstPlayer(Viewer),
    /// Keep the entire opening hand.
    Keep,
    /// Return the entire hand to the bottom in this order, then draw four cards.
    Mulligan(Vec<ObjectHandle>),
}

impl Game {
    /// Create a typed game from host-validated decks and a source-checked effect selection.
    /// The host keeps the seed private and supplies the already determined first chooser.
    /// No arbitrary position, anonymous cards, physical identities or prototype programs enter.
    ///
    /// # Errors
    /// Returns owner-scoped deck failures or an authority-only initialization failure.
    /// These startup failures are distinct from a later submission's `EngineFault` result.
    pub fn start_player_game(
        selected: SelectedEffects,
        decks: [PlayerDeck; 2],
        first_chooser: Viewer,
        seed: &str,
    ) -> result::Result<Self, StrictStartError> {
        let (admitted, report) = Self::prepare_strict_player_decks(&selected, &decks)?;
        if !report.is_admitted() {
            return Err(StrictStartError::Admission(report));
        }
        let mut players = serde_json::Map::new();
        for (perspective, deck) in [Viewer::P1, Viewer::P2].into_iter().zip(decks) {
            let cards = |zone: &str, numbers: &[String]| {
                numbers.iter().enumerate().map(|(index, number)| {
                    json!({"id":format!("{}/{zone}/{index}", seat(perspective)),"card":number})
                }).collect::<Vec<_>>()
            };
            let mut player = json!({"leader":{},"deck_list":cards("deck", &deck.main),
                "evolve_deck_list":cards("evolve_deck", &deck.evolve)});
            match deck.construction {
                DeckConstruction::Class(class) => {
                    player["construction"] = json!("class");
                    player["leader"]["class"] = json!(class);
                }
                DeckConstruction::Title(title) => {
                    player["construction"] = json!("title");
                    player["title_code"] = json!(title);
                }
            }
            players.insert(seat(perspective).into(), player);
        }
        let setup = json!({"pregame":true,"players":players});
        let random = json!({"first_chooser":seat(first_chooser)});
        let mut game = Self::unopened(selected.catalogue, &setup, &random, seed)?;
        game.card_runtime = admitted.card_runtime;
        game.initialize_opening()?;
        // Validate the complete opening hand requirement before returning a live game.
        for viewer in [Viewer::P1, Viewer::P2] {
            let player = seat(viewer);
            let reserved = usize::from(
                !game.start_amulets(player)?.is_empty()
                    && game
                        .state
                        .flow
                        .opening()
                        .and_then(|opening| opening.queue.as_ref())
                        .is_some_and(|queue| {
                            Seat::parse(player).is_some_and(|seat| queue.contains(&seat))
                        }),
            );
            if game
                .zone_ids(player, "deck")
                .count()
                .saturating_sub(reserved)
                < 4
            {
                return Err(StrictStartError::OpeningHand(viewer));
            }
        }
        game.player_opening_question()?;
        game.enable_player_events();
        Ok(game)
    }

    pub(super) fn player_opening_question(&self) -> Result<Question> {
        if self.typed.is_some()
            || !self.prepared.is_empty()
            || self.internal_card_stage().is_some()
            || self.player_decision().is_some()
        {
            return Err(invalid("opening overlaps an authority continuation"));
        }
        let opening = self
            .state
            .flow
            .opening()
            .ok_or_else(|| invalid("not in opening"))?;
        let actor = self
            .opening_actor(opening)
            .map(viewer_for_seat)
            .ok_or_else(|| invalid("invalid opening actor"))?;
        let shape = match opening.stage {
            OpeningStage::Amulet => OpeningQuestion::StartAmulet(self.opening_cards(
                actor,
                self.start_amulets(seat(actor))?.iter().map(String::as_str),
            )?),
            OpeningStage::First => OpeningQuestion::FirstPlayer,
            OpeningStage::Mulligan { .. } => OpeningQuestion::Mulligan(
                self.opening_cards(actor, self.zone_ids(seat(actor), "hand"))?,
            ),
        };
        Ok(Question {
            token: QuestionToken {
                epoch: self.state.ir_epoch.value(),
                serial: self.player_epoch,
                action: true,
            },
            actor,
            purpose: QuestionPurpose::RuleChoice,
            shape: QuestionShape::Opening(shape),
            withdrawable: false,
        })
    }

    fn opening_cards<'member>(
        &self,
        actor: Viewer,
        ids: impl Iterator<Item = &'member str>,
    ) -> Result<Vec<CardObservation>> {
        ids.map(|id| self.observed_card(actor, id)).collect()
    }

    fn opening_payload(&self, actor: Viewer, answer: OpeningAnswer) -> Result<Value> {
        let opening = self
            .state
            .flow
            .opening()
            .ok_or_else(|| invalid("not in opening"))?;
        let mut payload = match (opening.stage, answer) {
            (OpeningStage::Amulet, OpeningAnswer::StartAmulet(handle)) => {
                let id = self.resolve_player_object(actor, &handle)?;
                if !self
                    .start_amulets(seat(actor))?
                    .iter()
                    .any(|candidate| candidate == id)
                {
                    return Err(invalid("ineligible opening amulet"));
                }
                json!({"do":"choose-start-amulet","object":id})
            }
            (OpeningStage::First, OpeningAnswer::FirstPlayer(first)) => {
                json!({"do":"choose-first","first":seat(first)})
            }
            (OpeningStage::Mulligan { .. }, OpeningAnswer::Keep) => {
                json!({"do":"mulligan","redo":false})
            }
            (OpeningStage::Mulligan { .. }, OpeningAnswer::Mulligan(handles)) => {
                let ids = handles
                    .iter()
                    .map(|handle| self.resolve_player_object(actor, handle))
                    .collect::<Result<Vec<_>>>()?;
                let unique = ids.iter().copied().collect::<BTreeSet<_>>();
                let mut hand = self.zone_ids(seat(actor), "hand");
                let hand_len = hand.clone().count();
                if ids.len() != hand_len
                    || unique.len() != hand_len
                    || hand.any(|id| !unique.contains(id))
                {
                    return Err(invalid("mulligan must order the entire hand"));
                }
                json!({"do":"mulligan","redo":true,"order":ids})
            }
            _ => return Err(invalid("answer belongs to another opening stage")),
        };
        payload["by"] = json!(seat(actor));
        Ok(payload)
    }

    pub(super) fn submit_player_opening(
        &mut self,
        actor: Viewer,
        token: QuestionToken,
        answer: OpeningAnswer,
        inputs: &super::InputCache,
    ) -> SubmissionKind {
        if self.player_fault.is_some() {
            return SubmissionKind::EngineFault;
        }
        if self.state.game.is_some() || self.state.flow.opening().is_none() {
            return SubmissionKind::Rejected;
        }
        let input = inputs.read(self, actor);
        let super::Input::Question(question) = input else {
            return if matches!(input, super::Input::EngineFault) {
                SubmissionKind::EngineFault
            } else {
                SubmissionKind::Rejected
            };
        };
        if question.actor != actor || question.token != token {
            return SubmissionKind::Rejected;
        }
        let payload = match self.opening_payload(actor, answer) {
            Ok(payload) => payload,
            Err(EngineFailure::Invalid(_)) => return SubmissionKind::Rejected,
            Err(error) => {
                self.player_fault = Some(error);
                return SubmissionKind::EngineFault;
            }
        };
        let Some(next) = self.player_epoch.checked_add(1) else {
            self.player_fault = Some(invalid("player input epoch exhausted"));
            return SubmissionKind::EngineFault;
        };
        let before = self.clone();
        let published = self.published_knowledge();
        if let Err(error) = self.apply_opening_decision(&payload) {
            self.player_fault = Some(match self.restore_player_state(before, &published) {
                Ok(()) => error,
                Err(restore) => restore,
            });
            self.player_epoch = next;
            return SubmissionKind::EngineFault;
        }
        self.player_epoch = next;
        self.advance_player_input_cached(inputs.enabled());
        if self.player_fault.is_some() {
            SubmissionKind::EngineFault
        } else {
            SubmissionKind::Applied
        }
    }
}
