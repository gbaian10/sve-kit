//! The one interface a seat's strategy answers through, whichever view it reads.

use super::{BasicPolicy, Choice, PolicyFailure};
use crate::game::player::observation::Observation;
use crate::game::player::{QuestionShape, SubmissionKind};
use sve_battle_contract::Command;
use sve_battle_contract::question::Question;

/// One open question and what its seat may know when answering it.
///
/// Both views describe the same stop, and the observation carries every card face the seat
/// knows, on the board or remembered. Neither view names the authority, the other seat's
/// private cards or their order, a seed, or the token that binds an answer.
#[derive(Clone, Copy, Debug)]
pub struct Stop<'stop> {
    /// The seat's authorized board.
    pub observation: &'stop Observation,
    /// The question's typed domain.
    pub question: &'stop QuestionShape,
    /// The question as the battle contract states it to the seat.
    pub wire: &'stop Question,
}

/// A strategy's answer to the stop it was given. Its host binds the answer to that question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    /// A typed answer; the host adds the question's token.
    Typed(Choice),
    /// What a player would send over the battle contract, naming the question by its id.
    Wire(Command),
}

/// One seat's strategy. Keep one instance per seat for a whole match and never show it
/// another seat's stop.
pub trait Strategy {
    /// Answer the seat's open question.
    ///
    /// # Errors
    /// The strategy has no complete answer for this question.
    fn answer(&mut self, stop: &Stop<'_>) -> Result<Reply, PolicyFailure>;

    /// What became of the reply this strategy just gave, told before it is asked again.
    fn submitted(&mut self, reply: &Reply, result: SubmissionKind);
}

impl Strategy for BasicPolicy {
    fn answer(&mut self, stop: &Stop<'_>) -> Result<Reply, PolicyFailure> {
        self.choose(stop.observation, stop.question)
            .map(Reply::Typed)
    }

    fn submitted(&mut self, reply: &Reply, result: SubmissionKind) {
        if let Reply::Typed(choice) = reply {
            self.record_submission(choice, result);
        }
    }
}
