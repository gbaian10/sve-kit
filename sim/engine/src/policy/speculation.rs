//! Hypothetical games a strategy may step, and the count of what stepping them costs.
//!
//! A [`Speculation`] comes from [`super::Stop::speculate`] alone. It runs the same rules as the
//! real game on a copy made of what its seat may know, and it shows that seat's projection of
//! the copy, never the copy itself.

use super::basic::reply;
use super::{Candidates, Choice, PolicyFailure, candidates};
use crate::game::Game;
use crate::game::player::observation::Observation;
use crate::game::player::{HostedGame, Input, Question, QuestionShape, SubmissionKind, Viewer};
use core::fmt;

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

/// Object counts from comparing the final branch to its origin. Writes later undone or
/// repeated with the same value are invisible to this comparison.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Written {
    /// Objects that differ from the origin's, new ones included.
    pub written: usize,
    /// Objects the branch holds.
    pub objects: usize,
}

/// What one think spent, counted by what was done and never by time: equal inputs give equal
/// counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meter {
    /// Decisions the meter lets be applied.
    pub budget: u64,
    /// Decisions applied to hypothetical games, by either seat: the unit of the budget.
    /// A pass, an order of triggers and a choice inside a resolution each count one; what
    /// the rules resolve by themselves counts nothing.
    pub edges: u64,
    /// Answers the rules refused, which changed nothing and are not edges.
    pub rejected: u64,
    /// Hypothetical games made: every deal of the hidden cards and every branch.
    pub copies: u64,
    /// One entry per finished step, in the order the steps were taken.
    pub written: Vec<Written>,
}

impl Meter {
    /// A meter that lets `budget` decisions be applied.
    #[must_use]
    pub const fn new(budget: u64) -> Self {
        Self {
            budget,
            edges: 0,
            rejected: 0,
            copies: 0,
            written: Vec::new(),
        }
    }

    /// Decisions the budget still allows.
    #[must_use]
    pub const fn left(&self) -> u64 {
        self.budget.saturating_sub(self.edges)
    }
}

/// One answer carried to where a main action is next chosen.
#[derive(Debug)]
pub struct Step {
    /// What became of the answer itself.
    pub kind: SubmissionKind,
    /// Whether a play in this step was returned to its origin, by the answer or by one of
    /// the default answers after it. Such a step leaves the board as it was.
    pub returned: bool,
    /// Whether the step reached a main action or the end of the game. It did not when the
    /// budget ran out or a question had no default answer.
    pub settled: bool,
    /// The game after the step.
    pub after: Speculation,
}

/// A hypothetical game as one seat may suppose it.
///
/// Hidden cards are dealt on the copy's own stream. Stepping a branch leaves its origin and
/// the host's game unchanged. See [`super::Stop::speculate`] for limitations on suspended rules.
pub struct Speculation {
    game: HostedGame,
    viewer: Viewer,
}

/// Why a hypothetical game asks no seat.
enum Closed {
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

    fn open(&self) -> Result<Box<Question>, Closed> {
        let game = self.game.game();
        let input = match game.input(self.viewer) {
            Input::Waiting(waiting) => game.input(waiting.actor),
            input @ (Input::Question(_) | Input::Finished { .. } | Input::EngineFault) => input,
        };
        match input {
            Input::Question(question) => Ok(question),
            Input::Finished { winner } => Err(Closed::Finished(winner)),
            Input::Waiting(_) | Input::EngineFault => Err(Closed::Fault),
        }
    }

    /// What the game waits for.
    #[must_use]
    pub fn standing(&self) -> Standing {
        match self.open() {
            Ok(question) => Standing::Asked {
                actor: question.actor,
                question: question.shape,
            },
            Err(Closed::Finished(winner)) => Standing::Finished { winner },
            Err(Closed::Fault) => Standing::Fault,
        }
    }

    /// The seat's own projection of this game. It costs about as much as a decision, so ask
    /// for it only where a position is scored. `None` when the game cannot be projected.
    #[must_use]
    pub fn observation(&self) -> Option<Observation> {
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
        if meter.left() == 0 {
            return None;
        }
        let question = self.open().ok()?;
        let kind = self
            .game
            .submit(question.actor, choice.command(question.token))
            .kind;
        if kind == SubmissionKind::Rejected {
            meter.rejected = meter.rejected.saturating_add(1);
        } else {
            meter.edges = meter.edges.saturating_add(1);
        }
        Some(kind)
    }

    /// Give every open question its default answer, for either seat, until a seat must choose
    /// a main action or the game ends: costs, targets, Quick windows and choices inside a
    /// resolution are passed this way. Returns whether such a point was reached and whether a
    /// play was returned to its origin on the way.
    pub fn settle(&mut self, meter: &mut Meter) -> (bool, bool) {
        let mut returned = false;
        loop {
            let question = match self.open() {
                Ok(question) => question,
                Err(Closed::Finished(_)) => return (true, returned),
                Err(Closed::Fault) => return (false, returned),
            };
            let Ok(Some(choice)) = reply(question.actor, &question.shape) else {
                // No default answer is an action window, which ends the step, or a question
                // the default policy cannot complete, which leaves it open.
                let window = matches!(question.shape, QuestionShape::ActionWindow(_));
                return (window, returned);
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

    /// One step: `choice` on a branch of this game, carried by [`Self::settle`] to the next
    /// main action of either seat or the end of the game. `None` when no seat is asked or the
    /// budget is already spent; this game itself is not changed.
    pub fn step(&self, choice: &Choice, meter: &mut Meter) -> Option<Step> {
        if meter.left() == 0 || self.open().is_err() {
            return None;
        }
        let mut after = self.branch(meter);
        let kind = after.advance(choice, meter)?;
        let (settled, returned) = match kind {
            SubmissionKind::Applied | SubmissionKind::Cancelled => after.settle(meter),
            SubmissionKind::Reverted => (
                matches!(
                    after.standing(),
                    Standing::Asked {
                        question: QuestionShape::ActionWindow(_),
                        ..
                    } | Standing::Finished { .. }
                ),
                true,
            ),
            SubmissionKind::Rejected | SubmissionKind::EngineFault => (false, false),
        };
        meter.written.push(after.written_since(self));
        Some(Step {
            kind,
            returned,
            settled,
            after,
        })
    }

    /// Object counts for the completed step relative to its origin.
    fn written_since(&self, origin: &Self) -> Written {
        let (written, objects) = self.game.game().objects_written_since(origin.game.game());
        Written { written, objects }
    }
}
