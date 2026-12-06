//! The one interface a seat's strategy answers through, whichever view it reads.

use super::{Choice, PolicyFailure};
use crate::battle::{AnswerError, InputProjection};
use crate::game::player::observation::Observation;
use crate::game::player::{QuestionShape, SubmissionKind, Viewer};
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
        })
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
