//! Where matches are opened: a session factory plus the card facts the run needs.

use crate::lineup::Lineup;
use crate::pool::{Deck, Pools};
use alloc::collections::BTreeMap;
use core::fmt;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use sve_battle_contract::Seat;
use sve_battle_host::LocalSession;
use sve_engine::game::player::Hypothesis;

/// Lowercase hexadecimal SHA-256 of a text, the form content identities are stated in.
pub(crate) fn sha256(text: &str) -> String {
    sha256_of(text.as_bytes())
}

pub(crate) fn sha256_of(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .flat_map(|byte| [byte >> 4_u8, byte & 15])
        .filter_map(|nibble| char::from_digit(u32::from(nibble), 16))
        .collect()
}

/// Seat controller in the host's setup document; self-play seats are always players.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Control {
    /// A wire player.
    Player,
}

/// The host's match parameters; a record keeps them verbatim.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setup {
    /// Decks in seat order.
    pub decks: [Deck; 2],
    /// Seat that chooses who goes first.
    pub first_chooser: Seat,
    /// Engine randomness seed.
    pub seed: String,
    /// Both seats answer over the wire.
    pub control: [Control; 2],
    /// Budget of the host's own policy seats; unused here.
    pub max_submissions: u64,
}

/// Opens a session for a setup, or says which load stage refused it.
pub type Open = Box<dyn Fn(&Setup) -> Result<LocalSession, String> + Send + Sync>;

/// Admits two deck lists, in seat order, as what a strategy may assume of hidden cards.
///
/// It reads the snapshot's public catalogue and the lists it is given, no match and no deck
/// it was not handed, and says which load stage refused them.
pub type Assume = Box<dyn Fn(&[Deck; 2]) -> Result<Hypothesis, String> + Send + Sync>;

/// One prepared snapshot: how to open matches on it and what its printings are.
pub struct Arena {
    /// Session factory.
    pub open: Open,
    /// Hypothesis factory for strategies that suppose hidden cards; absent where the arena
    /// can only open matches.
    pub assume: Option<Assume>,
    /// Construction pools over the admitted cards.
    pub pools: Pools,
    /// Listed decks drawn by weight in place of random construction.
    pub lineup: Option<Lineup>,
    /// Wire printing identifier of every deck reference.
    pub printings: BTreeMap<String, String>,
    /// Native card number of every wire printing identifier, for reports.
    pub numbers: BTreeMap<String, String>,
}

impl fmt::Debug for Arena {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Arena")
            .field("pools", &self.pools)
            .finish_non_exhaustive()
    }
}

impl Arena {
    /// The card number of a wire printing, or the identifier itself when unknown.
    #[must_use]
    pub fn number<'text>(&'text self, printing: &'text str) -> &'text str {
        self.numbers.get(printing).map_or(printing, String::as_str)
    }
}
