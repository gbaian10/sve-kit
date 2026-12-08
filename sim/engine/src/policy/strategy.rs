//! The one interface a seat's strategy answers through, whichever view it reads.

use super::{Choice, Meter, PolicyFailure, Speculation};
use crate::battle::{AnswerError, InputProjection};
use crate::game::Game;
use crate::game::player::observation::Observation;
use crate::game::player::{Hypothesis, QuestionShape, SpeculationError, SubmissionKind, Viewer};
use core::fmt;
use sve_battle_contract::question::Question;
use sve_battle_contract::{BattleInput, Command};

/// One open question and what its seat may know when answering it.
///
/// Both views describe the same stop, and the observation carries every card face the seat
/// knows, on the board or remembered. Neither view names the authority, the other seat's
/// private cards or their order, a seed, or the token that binds an answer.
#[derive(Clone, Copy)]
pub struct Stop<'stop> {
    observation: &'stop Observation,
    question: &'stop QuestionShape,
    wire: &'stop Question,
    /// What the seat was shown, which says a typed choice in the contract's terms.
    shown: &'stop InputProjection,
    /// The position behind the two views. Nothing reads it but [`Self::speculate`], which
    /// keeps of it only what the seat may know.
    authority: Option<&'stop Game>,
}

impl fmt::Debug for Stop<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The binding behind the two views is the authority's.
        f.debug_struct("Stop")
            .field("observation", &self.observation)
            .field("question", &self.question)
            .field("wire", &self.wire)
            .finish_non_exhaustive()
    }
}

impl<'stop> Stop<'stop> {
    /// The stop a seat is at: its board, its question's typed domain and what the seat was
    /// shown of that same question. `None` when `shown` asks nothing.
    #[must_use]
    pub fn new(
        observation: &'stop Observation,
        question: &'stop QuestionShape,
        shown: &'stop InputProjection,
    ) -> Option<Self> {
        let BattleInput::Question { question: wire } = shown.input() else {
            return None;
        };
        Some(Self {
            observation,
            question,
            wire,
            shown,
            authority: None,
        })
    }

    /// The same stop, open to [`Self::speculate`]. `authority` must be the game both views
    /// were taken from: a supposed game keeps what that game's seat may know.
    #[must_use]
    pub const fn over(mut self, authority: &'stop Game) -> Self {
        self.authority = Some(authority);
        self
    }

    /// A hypothetical game at this stop, made of what the seat may know: the cards it can
    /// locate stay, every other card is dealt again from `hypothesis` on the stream `seed`
    /// names. Only a stop at which the seat chooses a main action has one. The position behind
    /// the stop stays unchanged, and the copy is counted in `meter`, the one meter of this
    /// think.
    ///
    /// # Errors
    /// The host opened no position to this stop, the seat is not choosing a main action, the
    /// hypothesis was prepared from other sources or does not cover what the seat knows, or
    /// the position cannot be copied.
    pub fn speculate(
        &self,
        hypothesis: &Hypothesis,
        seed: u64,
        meter: &mut Meter,
    ) -> Result<Speculation, SpeculationError> {
        let viewer = self.observation.viewer;
        let authority = self.authority.ok_or(SpeculationError::Unavailable)?;
        let supposed = Speculation::new(authority.hypothetical(viewer, hypothesis, seed)?, viewer);
        // A choice names its option by position, so it means the same only in the same
        // question. The copy asks it, unless the stop was not taken from `authority` or an
        // action's legality reads a place the seat cannot see.
        if !supposed.asks(viewer, self.question) {
            return Err(SpeculationError::Position);
        }
        meter.copies = meter.copies.saturating_add(1);
        Ok(supposed)
    }

    /// The seat's authorized board.
    #[must_use]
    pub const fn observation(&self) -> &'stop Observation {
        self.observation
    }

    /// The question's typed domain.
    #[must_use]
    pub const fn question(&self) -> &'stop QuestionShape {
        self.question
    }

    /// The question as the battle contract states it to the seat.
    #[must_use]
    pub const fn wire(&self) -> &'stop Question {
        self.wire
    }

    /// The command a player would send to give `choice`, an answer chosen from the typed
    /// domain.
    ///
    /// # Errors
    /// The question as the contract states it has no answer that means `choice`.
    pub fn command(&self, choice: &Choice) -> Result<Command, AnswerError> {
        self.shown
            .bind_answer(self.observation.viewer, |token| choice.command(token))
    }

    /// A copy of this stop that no longer borrows from the session, so that it can be answered
    /// after the session has moved on.
    #[must_use]
    pub fn to_owned_stop(self) -> OwnedStop {
        OwnedStop {
            observation: self.observation.clone(),
            question: self.question.clone(),
            wire: self.wire.clone(),
            shown: self.shown.clone(),
            authority: self.authority.cloned(),
        }
    }
}

/// A stop that holds its own copy of everything it borrowed, the position behind its views
/// included. It is read only as the stop it copies, through [`Self::stop`], and so allows
/// nothing that stop did not.
pub struct OwnedStop {
    observation: Observation,
    question: QuestionShape,
    wire: Question,
    shown: InputProjection,
    authority: Option<Game>,
}

impl fmt::Debug for OwnedStop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The stop's own record, which leaves out the position behind the views.
        self.stop().fmt(f)
    }
}

impl OwnedStop {
    /// The stop this copy was taken from.
    #[must_use]
    pub const fn stop(&self) -> Stop<'_> {
        Stop {
            observation: &self.observation,
            question: &self.question,
            wire: &self.wire,
            shown: &self.shown,
            authority: self.authority.as_ref(),
        }
    }
}

/// One seat's strategy. Keep one instance per seat for a whole match and never show it
/// another seat's stop.
pub trait Strategy {
    /// The fixed player perspective this instance may be shown.
    fn viewer(&self) -> Viewer;

    /// Answer the seat's open question with the command a player would send for it. A
    /// strategy that chooses from the typed domain states its choice with [`Stop::command`].
    ///
    /// # Errors
    /// The strategy has no complete answer for this question.
    fn answer(&mut self, stop: &Stop<'_>) -> Result<Command, PolicyFailure>;

    /// What became of the command this strategy just gave, told before it is asked again.
    fn submitted(&mut self, command: &Command, result: SubmissionKind);
}
