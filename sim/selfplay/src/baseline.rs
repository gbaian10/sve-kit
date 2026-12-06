//! A pinned set of matches, each played to its end and checked by replaying it.
//!
//! A baseline file states the content it was written for, the count limits, the decks and the
//! matches, so later engine, bot and schedule work is measured on the same matches.

use crate::arena::{Arena, Control, Setup};
use crate::lineup::{DeckList, ListedDeck};
use crate::play::{End, Limits, Match, StepCost, diverged, play_seats, play_setup};
use crate::published::Published;
use crate::strategy::Kind;
use alloc::collections::BTreeMap;
use serde::{Deserialize, Serialize};
use std::fs::{read_to_string, write};
use std::time::Instant;
use sve_battle_contract::Seat;

/// SHA-256 of the content a baseline was written for, as the inputs' identity states it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pinned {
    /// Manifest of the public snapshot.
    pub snapshot: String,
    /// Program package.
    pub programs: String,
    /// Engine rules bound to the snapshot.
    pub rules: String,
}

/// One match of a baseline.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pairing {
    /// Labels of the decks in seat order.
    pub decks: [String; 2],
    /// Seat that chooses who goes first.
    pub first_chooser: Seat,
    /// Seeds the engine and every answer.
    pub seed: u64,
    /// The strategy at each seat, in seat order. Absent, both seats draw their answers from
    /// one random stream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strategies: Option<[Kind; 2]>,
}

/// A baseline file.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Baseline {
    /// Content the matches are pinned to.
    pub identity: Pinned,
    /// Count-based stops of every match.
    pub limits: Limits,
    /// Decks as a deck list spells them; a weight only has to be positive.
    pub decks: Vec<ListedDeck>,
    /// Matches in play order.
    pub matches: Vec<Pairing>,
}

/// A baseline match bound to its admitted decks.
#[derive(Clone, Debug)]
pub struct Fixture {
    /// The match as the file names it.
    pub pairing: Pairing,
    /// Positions of its decks among the admitted decks, in seat order.
    pub listed: [usize; 2],
    /// The host's match parameters.
    pub setup: Setup,
}

/// One baseline match as played, and how its replay compared.
#[derive(Clone, Debug, Serialize)]
pub struct Checked {
    /// The match as the file names it.
    #[serde(flatten)]
    pub pairing: Pairing,
    /// `finished` or the failure kind.
    pub end: &'static str,
    /// Winner of a finished match; absent for a draw and for a failure.
    pub winner: Option<Seat>,
    /// Turns begun by both seats.
    pub turns: u64,
    /// Submissions, rejected ones included.
    pub decisions: usize,
    /// Wall time of the first play from opening the match, in microseconds.
    pub wall_micros: u64,
    /// Time the seats took to answer, in microseconds.
    pub think_micros: u64,
    /// Host time of all submissions, in microseconds.
    pub engine_micros: u64,
    /// Time to serialize all messages, in microseconds.
    pub encode_micros: u64,
    /// SHA-256 of both seats' last updates, or an empty string if opening failed.
    pub board_sha256: String,
    /// What the replay of a finished match did not reproduce; a failed match is not replayed.
    pub diverged: Option<String>,
}

impl Baseline {
    /// Install the admitted lineup once every match is bound to its decks.
    ///
    /// # Errors
    /// The inputs are not the pinned content, a deck is refused or labelled twice, or a match
    /// names a deck the file does not list, or the schedule is empty.
    pub fn resolve(&self, published: &mut Published) -> Result<Vec<Fixture>, String> {
        let loaded = published.identity();
        for (name, pinned, stated) in [
            ("snapshot", &self.identity.snapshot, &loaded.snapshot.sha256),
            ("programs", &self.identity.programs, &loaded.programs.sha256),
            ("rules", &self.identity.rules, &loaded.rules.sha256),
        ] {
            if pinned != stated {
                return Err(format!(
                    "baseline: the inputs' {name} is {stated}, not the pinned {pinned}"
                ));
            }
        }
        let (lineup, refused) = published.admit_list(DeckList {
            decks: self.decks.clone(),
        });
        if !refused.is_empty() {
            let reasons: Vec<String> = refused
                .iter()
                .map(|deck| format!("{} ({})", deck.label, deck.reason))
                .collect();
            return Err(format!("baseline: refused decks: {}", reasons.join("; ")));
        }
        let mut decks = BTreeMap::new();
        for (position, (label, deck)) in lineup.decks().enumerate() {
            if decks.insert(label, (position, deck)).is_some() {
                return Err(format!("baseline: two decks are labelled {label}"));
            }
        }
        if self.matches.is_empty() {
            return Err("baseline: the file names no match".into());
        }
        let lookup = |label: &str| {
            decks
                .get(label)
                .copied()
                .ok_or_else(|| format!("baseline: a match names the unlisted deck {label}"))
        };
        let mut fixtures = Vec::with_capacity(self.matches.len());
        for pairing in &self.matches {
            let [first, second] = &pairing.decks;
            let (first_position, first_deck) = lookup(first)?;
            let (second_position, second_deck) = lookup(second)?;
            fixtures.push(Fixture {
                pairing: pairing.clone(),
                listed: [first_position, second_position],
                setup: Setup {
                    decks: [first_deck.clone(), second_deck.clone()],
                    first_chooser: pairing.first_chooser,
                    seed: pairing.seed.to_string(),
                    control: [Control::Player, Control::Player],
                    max_submissions: 0,
                },
            });
        }
        published.install_lineup(lineup);
        Ok(fixtures)
    }
}

impl Fixture {
    /// Play the match and, when it finished, replay it.
    #[must_use]
    pub fn play(&self, arena: &Arena, limits: Limits) -> (Match, Checked) {
        let start = Instant::now();
        let (seed, setup) = (self.pairing.seed, self.setup.clone());
        let mut played = match self.pairing.strategies {
            Some(kinds) => play_seats(arena, seed, setup, kinds, limits),
            None => play_setup(arena, seed, setup, limits),
        };
        let wall_micros = u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX);
        played.listed = Some(self.listed);
        let (end, winner, diverged) = match &played.end {
            End::Finished { winner } => ("finished", *winner, diverged(arena, &played, limits)),
            End::Failed(failure) => (failure.kind, None, None),
        };
        let total = |pick: fn(&StepCost) -> u64| {
            played
                .costs
                .iter()
                .map(pick)
                .fold(0_u64, u64::saturating_add)
        };
        let checked = Checked {
            pairing: self.pairing.clone(),
            end,
            winner,
            turns: played.turns,
            decisions: played.record.steps.len(),
            wall_micros,
            think_micros: total(|cost| cost.think_micros),
            engine_micros: total(|cost| cost.engine_micros),
            encode_micros: total(|cost| cost.encode_micros),
            board_sha256: played.board_sha256.clone(),
            diverged,
        };
        (played, checked)
    }
}

/// Peak resident memory of this process in KiB, since it started or since the last
/// [`restart_peak`]; `None` where the system does not report it.
#[must_use]
pub fn peak_kib() -> Option<u64> {
    read_to_string("/proc/self/status")
        .ok()?
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:")?.trim().strip_suffix("kB"))?
        .trim()
        .parse()
        .ok()
}

/// Count the peak again from the memory in use now; `false` where the system cannot.
#[must_use]
pub fn restart_peak() -> bool {
    write("/proc/self/clear_refs", "5").is_ok()
}
