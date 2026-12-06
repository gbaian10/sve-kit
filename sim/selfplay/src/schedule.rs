//! A stated schedule: two strategies compared over pairing units drawn from a deck pool.
//!
//! A pairing unit fixes the decks at both seats, the seat that plays first and the engine
//! seed, and is played twice with the strategies' seats exchanged: each strategy plays each
//! deck and each turn order once. A unit is drawn from the schedule's seed and its own number
//! alone, through separate digests for the schedule's draws, the engine and each match's
//! strategies, so what is played does not depend on how many threads play it or in what
//! order they finish.

use crate::arena::{Arena, Control, Setup};
use crate::lineup::Lineup;
use crate::play::{End, Failure, Limits, Match, diverged, label, play_refereed};
use crate::report::spread;
use crate::strategy::Kind;
use alloc::collections::BTreeMap;
use core::sync::atomic::{AtomicU64, Ordering};
use rand::{RngExt as _, SeedableRng as _};
use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use std::sync::mpsc::channel;
use std::thread;
use std::time::Instant;
use sve_battle_contract::question::QuestionUse;
use sve_battle_contract::{MAX_SAFE_INTEGER, Seat};

/// A schedule file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Schedule {
    /// Names every draw: the decks, the first players and the seeds of all matches.
    pub seed: u64,
    /// Pairing units to play.
    pub pairs: u64,
    /// The two strategies compared: `a`, then `b`.
    pub strategies: [Kind; 2],
    /// Count-based stops of every match.
    pub limits: Limits,
}

/// One of the two strategies a schedule compares.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// The first strategy the schedule names.
    A,
    /// The second.
    B,
}

/// Who a match that did not reach a rules result is attributed to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Responsible {
    /// The authority, the host or this tool.
    Engine,
    /// Strategy `a`: its answer was missing or refused.
    A,
    /// Strategy `b`, likewise.
    B,
}

/// One pairing unit as the schedule draws it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pairing {
    /// Position in the schedule, from zero.
    pub pair: u64,
    /// Positions of the decks in the pool, in seat order.
    pub decks: [usize; 2],
    /// The seat that plays first in both matches.
    pub first_player: Seat,
    /// The host's match parameters, the same for both matches.
    pub setup: Setup,
    /// The seeds that name the two matches; a strategy that draws is seeded from its match's.
    pub seeds: [u64; 2],
}

/// One match of a pairing unit.
#[derive(Clone, Debug)]
pub struct Game {
    /// The strategies in seat order.
    pub seats: [Side; 2],
    /// The match as played.
    pub played: Match,
    /// Wall time of the play, in microseconds.
    pub play_micros: u64,
    /// What the replay of a finished match did not reproduce; `None` when it agreed or the
    /// match was not replayed.
    pub diverged: Option<String>,
}

/// A pairing unit with its two matches: strategy `a` at the first seat, then at the second.
#[derive(Clone, Debug)]
pub struct Paired {
    /// The unit as drawn.
    pub pairing: Pairing,
    /// Its matches.
    pub games: [Game; 2],
}

/// A match as the pair report states it. Nothing in it is a time, so a schedule gives the
/// same report on every run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GameLine {
    /// The seed that names the match.
    pub seed: u64,
    /// The strategies in seat order.
    pub seats: [Side; 2],
    /// `finished` or the failure kind.
    pub end: &'static str,
    /// Winner of a finished match; absent for a draw and for a failure.
    pub winner: Option<Side>,
    /// Who a failure or a replay that differed is attributed to; absent when a count limit
    /// stopped the match.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub responsible: Option<Responsible>,
    /// The failure's diagnostic.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// The seat that played first, once the opening established it.
    pub first_player: Option<Seat>,
    /// Turns begun by both seats.
    pub turns: u64,
    /// Submissions, rejected ones included.
    pub decisions: usize,
    /// Submissions by the receipt they got.
    pub receipts: BTreeMap<String, u64>,
    /// SHA-256 of both seats' last updates.
    pub board_sha256: String,
    /// What a replay did not reproduce.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diverged: Option<String>,
}

/// A pairing unit as the pair report states it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PairLine {
    /// Position in the schedule, from zero.
    pub pair: u64,
    /// Labels of the decks in seat order.
    pub decks: [String; 2],
    /// The seat scheduled to play first in both matches.
    pub first_player: Seat,
    /// The engine seed of both matches.
    pub engine_seed: String,
    /// The matches: strategy `a` at the first seat, then at the second.
    pub games: [GameLine; 2],
}

/// A number drawn from the schedule's seed for one purpose of one pairing unit.
fn drawn(purpose: &str, seed: u64, pair: u64) -> u64 {
    Sha256::digest(format!("sve-selfplay schedule {purpose} {seed} {pair}"))
        .iter()
        .take(8)
        .fold(0, |digest, byte| (digest << 8_u8) | u64::from(*byte))
}

/// The engine seed of a pairing unit, as its setup takes it and its pair report states it.
pub(super) fn engine_seed(seed: u64, pair: u64) -> String {
    drawn("engine", seed, pair).to_string()
}

/// The authority answers for what it did; a strategy for an answer it did not give or that
/// was refused; nobody for a match the count limits stopped. The first-player question is
/// the referee's to answer, so no strategy answers for it.
fn responsible(failure: &Failure, seats: [Side; 2]) -> Option<Responsible> {
    let [first, second] = seats;
    match (failure.kind, failure.seat) {
        ("decision_limit" | "event_limit", _) => None,
        ("no_answer" | "rejected", Some(seat))
            if failure.usage != Some(QuestionUse::FirstPlayer) =>
        {
            Some(match if seat == Seat::P1 { first } else { second } {
                Side::A => Responsible::A,
                Side::B => Responsible::B,
            })
        }
        _ => Some(Responsible::Engine),
    }
}

impl Game {
    fn line(&self) -> GameLine {
        let played = &self.played;
        let [first, second] = self.seats;
        let (end, winner, responsible, detail) = match &played.end {
            End::Finished { winner } => (
                "finished",
                winner.map(|seat| if seat == Seat::P1 { first } else { second }),
                self.diverged.as_ref().map(|_| Responsible::Engine),
                None,
            ),
            End::Failed(failure) => (
                failure.kind,
                None,
                responsible(failure, self.seats),
                Some(failure.detail.clone()),
            ),
        };
        let mut receipts = BTreeMap::<String, u64>::new();
        for step in &played.record.steps {
            let count = receipts.entry(label(&step.result)).or_default();
            *count = count.saturating_add(1);
        }
        GameLine {
            seed: played.record.seed,
            seats: self.seats,
            end,
            winner,
            responsible,
            detail,
            first_player: played.first_player,
            turns: played.turns,
            decisions: played.record.steps.len(),
            receipts,
            board_sha256: played.board_sha256.clone(),
            diverged: self.diverged.clone(),
        }
    }
}

impl Paired {
    /// The unit as the pair report states it, its decks named as the pool labels them.
    #[must_use]
    pub fn line(&self, lineup: &Lineup) -> PairLine {
        let pairing = &self.pairing;
        let [first, second] = &self.games;
        PairLine {
            pair: pairing.pair,
            decks: pairing
                .decks
                .map(|position| lineup.label(position).to_owned()),
            first_player: pairing.first_player,
            engine_seed: pairing.setup.seed.clone(),
            games: [first.line(), second.line()],
        }
    }
}

impl Schedule {
    /// The pairing unit at `pair`, or `None` when the pool has no deck to draw.
    #[must_use]
    pub fn pairing(&self, lineup: &Lineup, pair: u64) -> Option<Pairing> {
        let mut draws = ChaCha8Rng::seed_from_u64(drawn("draws", self.seed, pair));
        let (first, first_deck) = lineup.draw(&mut draws)?;
        let (second, second_deck) = lineup.draw(&mut draws)?;
        let first_player = if draws.random() { Seat::P1 } else { Seat::P2 };
        Some(Pairing {
            pair,
            decks: [first, second],
            first_player,
            setup: Setup {
                decks: [first_deck, second_deck],
                // The referee answers whoever is asked; asking the first player keeps the
                // opening the one of a player who chose to go first.
                first_chooser: first_player,
                seed: engine_seed(self.seed, pair),
                control: [Control::Player, Control::Player],
                max_submissions: 0,
            },
            // A match seed stays in the range a JSON reader keeps exact.
            seeds: ["match 0", "match 1"]
                .map(|game| drawn(game, self.seed, pair) & MAX_SAFE_INTEGER),
        })
    }

    fn play(&self, arena: &Arena, pairing: &Pairing, replays: bool) -> [Game; 2] {
        let [a, b] = self.strategies;
        let game = |seats: [Side; 2], seed: u64| {
            let kinds = seats.map(|side| match side {
                Side::A => a,
                Side::B => b,
            });
            let start = Instant::now();
            let mut played = play_refereed(
                arena,
                seed,
                pairing.setup.clone(),
                kinds,
                pairing.first_player,
                self.limits,
            );
            let play_micros = u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX);
            played.listed = Some(pairing.decks);
            // A match that stopped short replays to the end of its record, not to its failure.
            let diverged = (replays && matches!(played.end, End::Finished { .. }))
                .then(|| diverged(arena, &played, self.limits))
                .flatten();
            Game {
                seats,
                played,
                play_micros,
                diverged,
            }
        };
        let [first, second] = pairing.seeds;
        [
            game([Side::A, Side::B], first),
            game([Side::B, Side::A], second),
        ]
    }

    /// Play every pairing unit on `jobs` threads and hand each to `sink` on the calling
    /// thread in the schedule's order, whatever order they finish in. With `replays`, every
    /// match that finished is also replayed and compared.
    ///
    /// # Errors
    /// The arena has no deck pool to draw from, or what `sink` returned: no pairing unit is
    /// started after that.
    pub fn run<F>(
        &self,
        arena: &Arena,
        jobs: usize,
        replays: bool,
        mut sink: F,
    ) -> Result<(), String>
    where
        F: FnMut(Paired) -> Result<(), String>,
    {
        let lineup = arena
            .lineup
            .as_ref()
            .filter(|lineup| !lineup.is_empty())
            .ok_or("schedule: the arena has no deck pool")?;
        let next = AtomicU64::new(0);
        let play_next = || {
            let pair = next
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |pair| {
                    (pair < self.pairs).then(|| pair.saturating_add(1))
                })
                .ok()?;
            let pairing = self.pairing(lineup, pair)?;
            let games = self.play(arena, &pairing, replays);
            Some(Paired { pairing, games })
        };
        let (sender, receiver) = channel();
        thread::scope(|scope| {
            let threads = jobs.min(usize::try_from(self.pairs).unwrap_or(usize::MAX));
            // The caller plays as well as writing reports, so both fit in the thread budget.
            for _ in 1..threads {
                let sender = sender.clone();
                let play_next = &play_next;
                scope.spawn(move || {
                    while let Some(paired) = play_next() {
                        if sender.send(paired).is_err() {
                            break;
                        }
                    }
                });
            }
            drop(sender);
            let mut early = BTreeMap::new();
            let mut due = 0_u64;
            let mut hand = |paired: Paired| {
                early.insert(paired.pairing.pair, paired);
                while let Some(ready) = early.remove(&due) {
                    if let Err(error) = sink(ready) {
                        next.store(self.pairs, Ordering::Relaxed);
                        return Err(error);
                    }
                    due = due.saturating_add(1);
                }
                Ok(())
            };
            while let Some(paired) = play_next() {
                hand(paired)?;
                for ready in receiver.try_iter() {
                    hand(ready)?;
                }
            }
            for ready in receiver {
                hand(ready)?;
            }
            Ok(())
        })
    }
}

/// Results of strategy `a` over finished matches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
struct Results {
    wins: u64,
    losses: u64,
    draws: u64,
}

impl Results {
    const fn add(&mut self, winner: Option<Side>) {
        let count = match winner {
            Some(Side::A) => &mut self.wins,
            Some(Side::B) => &mut self.losses,
            None => &mut self.draws,
        };
        *count = count.saturating_add(1);
    }
}

/// Totals over the pairing units of a schedule.
#[derive(Debug, Default)]
pub struct Standing {
    finished: u64,
    pairs_finished: u64,
    overall: Results,
    first: Results,
    second: Results,
    failed: BTreeMap<(&'static str, Option<Responsible>), u64>,
    diverged: u64,
    think_micros: [Vec<u64>; 2],
    play_micros: Vec<u64>,
}

impl Standing {
    /// Add one pairing unit and its line of the pair report.
    pub fn add(&mut self, paired: &Paired, line: &PairLine) {
        let mut both = true;
        for (game, stated) in paired.games.iter().zip(&line.games) {
            self.play_micros.push(game.play_micros);
            if stated.diverged.is_some() {
                self.diverged = self.diverged.saturating_add(1);
            }
            let [first_seat, second_seat] = game.seats;
            for (step, cost) in game.played.record.steps.iter().zip(&game.played.costs) {
                let side = if step.seat == Seat::P1 {
                    first_seat
                } else {
                    second_seat
                };
                let [a, b] = &mut self.think_micros;
                match side {
                    Side::A => a.push(cost.think_micros),
                    Side::B => b.push(cost.think_micros),
                }
            }
            if stated.end != "finished" {
                both = false;
                let count = self
                    .failed
                    .entry((stated.end, stated.responsible))
                    .or_default();
                *count = count.saturating_add(1);
                continue;
            }
            self.finished = self.finished.saturating_add(1);
            self.overall.add(stated.winner);
            let a_first = (first_seat == Side::A) == (line.first_player == Seat::P1);
            if a_first {
                self.first.add(stated.winner);
            } else {
                self.second.add(stated.winner);
            }
        }
        if both {
            self.pairs_finished = self.pairs_finished.saturating_add(1);
        }
    }

    /// Matches whose replay did not reproduce them.
    #[must_use]
    pub const fn diverged(&self) -> u64 {
        self.diverged
    }

    /// The totals as fields of a run's summary.
    #[must_use]
    pub fn summary(&self) -> Value {
        let failed: Vec<Value> = self
            .failed
            .iter()
            .map(|((end, responsible), count)| {
                json!({"end": end, "responsible": responsible, "count": count})
            })
            .collect();
        let [a, b] = &self.think_micros;
        json!({
            "finished": self.finished,
            "pairs_finished": self.pairs_finished,
            "results": {"a": self.overall, "a_first": self.first, "a_second": self.second},
            "failed": failed,
            "diverged": self.diverged,
            "think_micros": {"a": spread(a), "b": spread(b)},
            "play_micros": spread(&self.play_micros),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Responsible, Side, responsible};
    use crate::play::Failure;
    use serde_json::Value;
    use sve_battle_contract::Seat;
    use sve_battle_contract::question::QuestionUse;

    fn failure(kind: &'static str, seat: Option<Seat>, usage: Option<QuestionUse>) -> Failure {
        Failure {
            kind,
            detail: String::new(),
            seat,
            usage,
            cards: Vec::new(),
            context: Vec::new(),
            board: Value::Null,
            native: String::new(),
        }
    }

    #[test]
    fn a_failure_is_attributed_to_the_authority_or_the_strategy_that_was_asked() {
        let exchanged = [Side::B, Side::A];
        let (asked, ruled) = (QuestionUse::MainAction, QuestionUse::FirstPlayer);
        for (kind, seat, usage, expected) in [
            ("engine_fault", None, None, Some(Responsible::Engine)),
            ("invariant", Some(Seat::P1), None, Some(Responsible::Engine)),
            (
                "no_answer",
                Some(Seat::P1),
                Some(asked),
                Some(Responsible::B),
            ),
            (
                "rejected",
                Some(Seat::P2),
                Some(asked),
                Some(Responsible::A),
            ),
            // The referee answers the first-player question, whichever seat is asked.
            (
                "rejected",
                Some(Seat::P2),
                Some(ruled),
                Some(Responsible::Engine),
            ),
            ("decision_limit", None, None, None),
        ] {
            assert_eq!(
                responsible(&failure(kind, seat, usage), exchanged),
                expected,
                "{kind}"
            );
        }
    }
}
