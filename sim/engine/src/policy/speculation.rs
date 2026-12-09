//! Hypothetical games a strategy may step, and the count of what stepping them costs.
//!
//! A [`Speculation`] comes from [`super::Stop::speculate`] alone. It runs the same rules as the
//! real game on a copy made of what its seat may know, and it shows that seat's projection of
//! the copy, never the copy itself.

use super::basic::{main_choice, reply};
use super::{BasicPolicy, Candidates, Choice, PolicyFailure, candidates};
use crate::game::Game;
use crate::game::player::observation::{BoardTotals, Observation};
use crate::game::player::{
    Answer, HostedGame, Input, Question, QuestionPurpose, QuestionShape, QuestionToken,
    SubmissionKind, Viewer,
};
use core::fmt;

#[cfg(test)]
mod tests;

/// What a hypothetical game waits for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    /// A seat must answer. The other seat's question is the supposed game's own: it lists
    /// the cards that game dealt that seat, not cards the real seat holds.
    Asked {
        /// The seat that must answer.
        actor: Viewer,
        /// The question as the supposed game puts it to that seat.
        question: QuestionShape,
    },
    /// The rules ended the game; no winner is a draw.
    Finished {
        /// Winning seat, if the game was not drawn.
        winner: Option<Viewer>,
    },
    /// The rules could not continue. Why stays inside the copy.
    Fault,
}

/// What one think spent, counted by what was done and never by time: equal inputs give equal
/// counts.
///
/// One meter serves one think. Every hypothetical game the think makes, from whatever
/// hypothesis and seed, is made and stepped through that same meter, so its budget bounds
/// the whole think. A strategy that kept one meter per sample would spend the budget once
/// per sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Meter {
    /// Answers the meter lets the rules take up.
    pub budget: u64,
    /// Answers the rules carried out in hypothetical games, by either seat: the unit of the
    /// budget. A pass, an order of triggers and a choice inside a resolution each count one,
    /// as does a play the rules returned to its origin; what the rules resolve by themselves
    /// counts nothing.
    pub edges: u64,
    /// Answers the rules refused, which changed nothing and are charged nothing.
    pub rejected: u64,
    /// Answers the rules failed on. The game they were given to answers nothing afterwards,
    /// so whether the rules had begun to carry them out is never seen; each is charged to
    /// the budget as an edge is.
    pub faults: u64,
    /// Hypothetical games made: every deal of the hidden cards and every branch.
    pub copies: u64,
}

impl Meter {
    /// A meter that lets the rules take up `budget` answers.
    #[must_use]
    pub const fn new(budget: u64) -> Self {
        Self {
            budget,
            edges: 0,
            rejected: 0,
            faults: 0,
            copies: 0,
        }
    }

    /// Answers the budget still allows.
    #[must_use]
    pub const fn left(&self) -> u64 {
        self.budget
            .saturating_sub(self.edges)
            .saturating_sub(self.faults)
    }

    /// Count one answer by what the rules made of it.
    const fn charge(&mut self, kind: SubmissionKind) {
        let count = match kind {
            SubmissionKind::Applied | SubmissionKind::Cancelled | SubmissionKind::Reverted => {
                &mut self.edges
            }
            SubmissionKind::Rejected => &mut self.rejected,
            SubmissionKind::EngineFault => &mut self.faults,
        };
        *count = count.saturating_add(1);
    }
}

/// One answer carried to where its seat next chooses a main action.
#[derive(Debug)]
pub struct Step {
    /// What became of the answer itself.
    pub kind: SubmissionKind,
    /// Whether the play the answer began was returned to its origin, by the answer or by one
    /// of the default answers that completed it. Such an answer leaves the board as it was.
    pub returned: bool,
    /// Whether the step reached its seat's next main action or the end of the game. It did
    /// not when the budget ran out or a question had no default answer.
    pub settled: bool,
    /// The game after the step.
    pub after: Speculation,
}

/// A hypothetical game as one seat may suppose it.
///
/// Hidden cards are dealt on the copy's own stream. Stepping a branch leaves its origin and
/// the host's game unchanged.
pub struct Speculation {
    game: HostedGame,
    viewer: Viewer,
}

/// Why a hypothetical game asks no seat.
pub(super) enum Closed {
    Finished(Option<Viewer>),
    Fault,
}

impl fmt::Debug for Speculation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Speculation")
            .field("viewer", &self.viewer)
            .finish_non_exhaustive()
    }
}

impl Speculation {
    pub(crate) fn new(game: Game, viewer: Viewer) -> Self {
        Self {
            game: HostedGame::new(game),
            viewer,
        }
    }

    fn open(&self) -> Result<&Question, Closed> {
        let input = match self.game.input(self.viewer) {
            Input::Waiting(waiting) => self.game.input(waiting.actor),
            input @ (Input::Question(_) | Input::Finished { .. } | Input::EngineFault) => input,
        };
        match input {
            Input::Question(question) => Ok(question),
            Input::Finished { winner } => Err(Closed::Finished(*winner)),
            Input::Waiting(_) | Input::EngineFault => Err(Closed::Fault),
        }
    }

    pub(super) fn position(&self) -> Result<(Viewer, bool), Closed> {
        if let Some((actor, _, purpose)) = self.game.deferred_question() {
            return Ok((actor, purpose == QuestionPurpose::MainAction));
        }
        self.open().map(|question| {
            (
                question.actor,
                matches!(question.shape, QuestionShape::ActionWindow(_)),
            )
        })
    }

    pub(super) fn asks(&self, actor: Viewer, shape: &QuestionShape) -> bool {
        self.open()
            .is_ok_and(|question| question.actor == actor && &question.shape == shape)
    }

    /// What the game waits for.
    #[must_use]
    pub fn standing(&self) -> Standing {
        match self.open() {
            Ok(question) => Standing::Asked {
                actor: question.actor,
                question: question.shape.clone(),
            },
            Err(Closed::Finished(winner)) => Standing::Finished { winner },
            Err(Closed::Fault) => Standing::Fault,
        }
    }

    /// The seat's own projection of this game, if it can be built and no fault is known.
    ///
    /// Listing main or Quick answers is deferred. If listing later fails, [`Self::standing`]
    /// reports [`Standing::Fault`] and [`Self::candidates`] returns an empty list. A step that
    /// needs the failed question cannot submit an answer.
    #[must_use]
    pub fn observation(&self) -> Option<Observation> {
        // Listing costs a declaration probe per candidate, and most scored positions are never
        // expanded.
        if self.game.deferred_question().is_none() && matches!(self.open(), Err(Closed::Fault)) {
            return None;
        }
        self.observe_position()
    }

    pub(super) fn observe_board_totals(&self) -> Option<BoardTotals> {
        self.game.game().observe_board_totals(self.viewer).ok()
    }

    pub(super) fn observe_position(&self) -> Option<Observation> {
        self.game.game().observe(self.viewer).ok()
    }

    /// The answers the open question admits, at most `limit`, for whichever seat is asked.
    /// Empty when no seat is asked.
    ///
    /// # Errors
    /// Returns malformed-question or search-budget errors, as [`candidates`] does.
    pub fn candidates(&self, limit: usize) -> Result<Candidates, PolicyFailure> {
        match self.open() {
            Ok(question) => candidates(&question.shape, limit),
            Err(Closed::Finished(_) | Closed::Fault) => Ok(Candidates {
                choices: Vec::new(),
                partial: false,
            }),
        }
    }

    /// A separate game at the same stop.
    #[must_use]
    pub fn branch(&self, meter: &mut Meter) -> Self {
        meter.copies = meter.copies.saturating_add(1);
        Self {
            game: self.game.fork(),
            viewer: self.viewer,
        }
    }

    /// Give `choice` for the seat that is asked. `None`, with nothing submitted, when no seat
    /// is asked or the budget is spent.
    pub fn advance(&mut self, choice: &Choice, meter: &mut Meter) -> Option<SubmissionKind> {
        self.advance_with(choice, meter, None)
    }

    fn advance_with(
        &mut self,
        choice: &Choice,
        meter: &mut Meter,
        preferred: Option<(Viewer, QuestionToken)>,
    ) -> Option<SubmissionKind> {
        #[cfg(feature = "bench-steps")]
        if let Some(result) = super::bench_steps::intercept(self, choice, |branch| {
            branch.advance_inner(choice, meter, preferred)
        }) {
            return result;
        }
        self.advance_inner(choice, meter, preferred)
    }

    fn advance_inner(
        &mut self,
        choice: &Choice,
        meter: &mut Meter,
        preferred: Option<(Viewer, QuestionToken)>,
    ) -> Option<SubmissionKind> {
        if meter.left() == 0 {
            return None;
        }
        let (actor, token, selected) = if let Some((actor, token)) = preferred
            && let Choice::MainAction { intent, .. } = choice
        {
            (actor, token, Some(intent))
        } else if matches!(choice, Choice::Decision(Answer::Quick(None)))
            && let Some((actor, token, QuestionPurpose::QuickWindow)) =
                self.game.deferred_question()
        {
            (actor, token, None)
        } else {
            let question = self.open().ok()?;
            (question.actor, question.token, None)
        };
        let kind = self
            .game
            .apply_command(actor, choice.command(token), selected);
        meter.charge(kind);
        Some(kind)
    }

    /// The current hypothetical question for benchmark workload classification.
    #[cfg(feature = "bench-steps")]
    #[must_use]
    pub fn bench_question(&self) -> Option<Box<Question>> {
        self.open().ok().map(|question| Box::new(question.clone()))
    }

    /// Give every open question its default answer, for either seat, until a seat must choose
    /// a main action or the game ends: costs, targets, Quick windows and choices inside a
    /// resolution are passed this way. Returns whether such a point was reached and whether a
    /// play was returned to its origin on the way.
    pub fn settle(&mut self, meter: &mut Meter) -> (bool, bool) {
        let mut returned = false;
        loop {
            let choice = match self.game.deferred_question() {
                Some((_, _, QuestionPurpose::MainAction)) => return (true, returned),
                Some((_, _, QuestionPurpose::QuickWindow)) => Choice::Decision(Answer::Quick(None)),
                _ => {
                    let question = match self.open() {
                        Ok(question) => question,
                        Err(Closed::Finished(_)) => return (true, returned),
                        Err(Closed::Fault) => return (false, returned),
                    };
                    let Ok(Some(choice)) = reply(question.actor, &question.shape) else {
                        return (
                            matches!(question.shape, QuestionShape::ActionWindow(_)),
                            returned,
                        );
                    };
                    choice
                }
            };
            match self.advance(&choice, meter) {
                Some(SubmissionKind::Applied | SubmissionKind::Cancelled) => {}
                Some(SubmissionKind::Reverted) => returned = true,
                Some(SubmissionKind::Rejected | SubmissionKind::EngineFault) | None => {
                    return (false, returned);
                }
            }
        }
    }

    /// Whether this game's seat is to choose a main action, or the game has ended.
    fn decides(&self) -> bool {
        match self.position() {
            Ok((actor, main)) => actor == self.viewer && main,
            Err(Closed::Finished(_)) => true,
            Err(Closed::Fault) => false,
        }
    }

    /// Have the default policy choose the other seat's main actions, each completed by
    /// [`Self::settle`], until this game's seat is to choose one or the game ends. Returns
    /// whether such a point was reached.
    fn await_turn(&mut self, meter: &mut Meter) -> bool {
        let other = match self.viewer {
            Viewer::P1 => Viewer::P2,
            Viewer::P2 => Viewer::P1,
        };
        let mut policy = BasicPolicy::new(other);
        loop {
            match self.position() {
                Ok((actor, _)) if actor == other => {}
                Ok(_) | Err(Closed::Finished(_)) => return self.decides(),
                Err(Closed::Fault) => return false,
            }
            let Ok(turn) = self.game.game().observed_turn(other) else {
                return false;
            };
            let (choice, preferred) = if let Some((actor, token, QuestionPurpose::MainAction)) =
                self.game.deferred_question()
            {
                let Ok(kinds) = policy.main_priority(turn) else {
                    return false;
                };
                let Ok(Some(intent)) = self.game.first_main_intent(actor, kinds) else {
                    return false;
                };
                let Some(choice) = main_choice(&intent) else {
                    return false;
                };
                (choice, Some((actor, token)))
            } else {
                let Ok(question) = self.open() else {
                    return false;
                };
                let Ok(choice) = policy.decide(turn, &question.shape) else {
                    return false;
                };
                (choice, None)
            };
            let kind = self.advance_with(&choice, meter, preferred);
            let Some(
                kind @ (SubmissionKind::Applied
                | SubmissionKind::Cancelled
                | SubmissionKind::Reverted),
            ) = kind
            else {
                return false;
            };
            policy.record_submission(&choice, kind);
            if !self.settle(meter).0 {
                return false;
            }
        }
    }

    /// One step: `choice` on a branch of this game, carried to where this game's seat next
    /// chooses a main action or to the end of the game. Whatever is asked on the way has the
    /// default policy's answer: [`Self::settle`] completes each play, and the other seat's
    /// main actions are the ones [`BasicPolicy`] would choose. Every answer either seat gives
    /// is charged to `meter`. `None` when no seat is asked or the budget is already spent;
    /// this game itself is not changed.
    pub fn step(&self, choice: &Choice, meter: &mut Meter) -> Option<Step> {
        if meter.left() == 0 || self.position().is_err() {
            return None;
        }
        let mut after = self.branch(meter);
        let kind = after.advance(choice, meter)?;
        let (completed, returned) = match kind {
            SubmissionKind::Applied | SubmissionKind::Cancelled => after.settle(meter),
            SubmissionKind::Reverted => (true, true),
            SubmissionKind::Rejected | SubmissionKind::EngineFault => (false, false),
        };
        let settled = completed && (after.decides() || after.await_turn(meter));
        Some(Step {
            kind,
            returned,
            settled,
            after,
        })
    }
}
