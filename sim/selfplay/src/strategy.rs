//! The strategies a seat can be given by name.

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use sve_battle_contract::question::{ChoiceValue, QuestionShape, QuestionUse};
use sve_battle_contract::{Answer, Command, Seat};
use sve_battle_host::wire::viewer_of;
use sve_engine::game::player::{Hypothesis, SubmissionKind, Viewer};
use sve_engine::policy::{PolicyFailure, Roster, Stop, Strategy, Think};

/// A strategy as a baseline and a record name it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Random answers inside the domain each question states.
    Random,
    /// The engine's basic policy.
    Basic,
    /// The engine's one-step policy, which supposes the cards its seat cannot see.
    Lookahead,
    /// The turn-planning policy.
    #[serde(rename = "fable-v2.1")]
    FableV21,
    /// The turn-planning policy with a 456-edge think.
    #[serde(rename = "fable-v2.1@456")]
    FableV21At456,
}

/// The seed the strategies of the match `seed` names draw from.
///
/// A baseline also uses the match number as its engine seed. The domain-separated digest
/// initializes the random seats' streams.
#[must_use]
pub fn drawn(seed: u64) -> u64 {
    Sha256::digest(format!("sve-selfplay strategies {seed}"))
        .iter()
        .take(8)
        .fold(0, |digest, byte| (digest << 8_u8) | u64::from(*byte))
}

impl Kind {
    /// A fresh instance for `seat` in the match `seed` names.
    ///
    /// A strategy that draws is given [`drawn`] of the seed, never the seed, and each seat
    /// its own stream.
    #[must_use]
    pub fn seat(self, seat: Seat, seed: u64) -> Box<dyn Strategy> {
        self.seat_assuming(seat, seed, None)
    }

    /// The engine roster's kind of the same name.
    #[must_use]
    pub const fn roster(self) -> Roster {
        match self {
            Self::Random => Roster::Random,
            Self::Basic => Roster::Basic,
            Self::Lookahead => Roster::Lookahead,
            Self::FableV21 => Roster::FableV21(Think::Standard),
            Self::FableV21At456 => Roster::FableV21(Think::Edges456),
        }
    }

    /// Whether a seat of this kind supposes hidden cards, and so plays as it is named only
    /// when it is given a hypothesis.
    #[must_use]
    pub const fn supposes(self) -> bool {
        self.roster().supposes()
    }

    /// [`Self::seat`] for a seat that may assume `assumed` of the cards it cannot see. A kind
    /// that supposes nothing ignores it.
    #[must_use]
    pub fn seat_assuming(
        self,
        seat: Seat,
        seed: u64,
        assumed: Option<Hypothesis>,
    ) -> Box<dyn Strategy> {
        // Each supposing seat supposes on a stream of its own; a random seat's stream is
        // already its seat's.
        let stream = match seat {
            Seat::P2 if self.supposes() => !drawn(seed),
            Seat::P1 | Seat::P2 => drawn(seed),
        };
        self.roster().seat(viewer_of(seat), assumed, stream)
    }
}

/// A seat's strategy with the opening's first-player question taken off it.
struct Refereed {
    seat: Box<dyn Strategy>,
    first: Seat,
    /// Whether the command last given was the referee's.
    ruled: bool,
}

impl Strategy for Refereed {
    fn viewer(&self) -> Viewer {
        self.seat.viewer()
    }

    fn answer(&mut self, stop: &Stop<'_>) -> Result<Command, PolicyFailure> {
        let question = stop.wire();
        self.ruled = question.usage == QuestionUse::FirstPlayer;
        if !self.ruled {
            return self.seat.answer(stop);
        }
        let QuestionShape::Choose { options, .. } = &question.shape else {
            return Err(PolicyFailure::InvalidQuestion);
        };
        let ruling = ChoiceValue::Seat { player: self.first };
        let option = options
            .iter()
            .find(|option| option.value == ruling)
            .ok_or(PolicyFailure::InvalidQuestion)?;
        Ok(Command::Answer {
            question_id: question.id.clone(),
            answer: Answer::Choose {
                chosen: vec![option.id.clone()],
            },
        })
    }

    fn submitted(&mut self, command: &Command, result: SubmissionKind) {
        // The strategy is told only of commands it gave.
        if !self.ruled {
            self.seat.submitted(command, result);
        }
    }
}

/// `seat` in a match whose schedule fixes who plays first: a referee answers the opening's
/// first-player question with `first`, and the strategy is neither asked nor told of it.
#[must_use]
pub(crate) fn refereed(seat: Box<dyn Strategy>, first: Seat) -> Box<dyn Strategy> {
    Box::new(Refereed {
        seat,
        first,
        ruled: false,
    })
}

#[cfg(test)]
mod tests {
    use super::drawn;

    /// Pinned: `replay-wasm.mjs` derives the same seeds, and another digest would have the
    /// strategies of every kept record answer differently.
    #[test]
    fn a_strategy_seed_is_a_digest_of_the_match_seed() {
        assert_eq!(drawn(0), 18_019_145_063_645_220_773);
        assert_eq!(drawn(2_807_000), 16_104_781_689_386_614_178);
    }
}
