//! The strategies a seat can be given by name.

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use sve_battle_contract::Seat;
use sve_battle_host::wire::viewer_of;
use sve_engine::policy::{BasicPolicy, RandomPolicy, Strategy};

/// A strategy as a baseline and a record name it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Random answers inside the domain each question states.
    Random,
    /// The engine's basic policy.
    Basic,
}

/// The seed the strategies of the match `seed` names draw from.
///
/// A baseline names the engine's seed by the same number, and no strategy may be handed that
/// one: this is a digest of it, which does not lead back.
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
        let viewer = viewer_of(seat);
        match self {
            Self::Random => Box::new(RandomPolicy::new(drawn(seed), viewer)),
            Self::Basic => Box::new(BasicPolicy::new(viewer)),
        }
    }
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
