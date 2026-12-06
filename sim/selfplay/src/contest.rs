//! A contest: the comparisons that judge strategies, sealed before they are developed.
//!
//! One file states each comparison's schedule and test, the data split, the compute budget
//! and how unfinished matches score; its SHA-256 is published before development starts.
//!
//! The judge reads the reports of the schedules a contest's comparisons were played as,
//! checks each against the comparison it answers and recomputes every figure from the pair
//! reports alone.

use crate::play::Limits;
use crate::schedule::{Responsible, Side, engine_seed};
use crate::strength::{Decision, Pair, Sequential, fixed};
use alloc::collections::{BTreeMap, BTreeSet};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs::read_to_string;
use std::path::Path;
use sve_battle_contract::Identity;

/// A contest file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Contest {
    /// The pool the comparisons are played on and the pools strategies are developed on.
    pub(super) split: Split,
    /// What every comparison is played under.
    pub(super) budget: Budget,
    /// How a match that reached no rules result is scored.
    pub(super) unfinished: Unfinished,
    /// The comparisons, each played as one schedule.
    pub(super) comparisons: Vec<Comparison>,
}

/// The data split, each pool named by the SHA-256 of its file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Split {
    /// The pool every comparison is played on, kept from development.
    held_out: String,
    /// The pools strategies may be developed and tuned on.
    practice: Vec<String>,
}

/// The compute every comparison is played under.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Budget {
    /// Threads playing each schedule.
    jobs: usize,
    /// Count-based stops of every match.
    limits: Limits,
}

/// The scoring of matches that reached no rules result. A match the authority, the host or
/// the tool failed always halts its comparison: it is investigated, fixed and played again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Unfinished {
    /// A match whose strategy gave no answer, or answers the authority refused.
    strategy: Forfeit,
    /// A match a count limit stopped.
    limit: Adjudication,
}

/// What a strategy's failure in a match counts as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Forfeit {
    /// The strategy at fault loses the match.
    Loss,
    /// The comparison halts there.
    Halt,
}

/// What a match a count limit stopped counts as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Adjudication {
    /// A draw.
    Draw,
    /// The comparison halts there.
    Halt,
}

/// One comparison: a schedule of the two strategies on the held-out pool and its test.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Comparison {
    /// Unique in the contest.
    name: String,
    /// The schedule's strategies, `a` then `b`, as a schedule names them.
    strategies: [String; 2],
    /// The schedule's seed.
    seed: u64,
    /// The schedule's pairing units: the sequential test's cap, or a baseline's sample.
    pairs: u64,
    /// How the pairs are judged.
    test: Test,
}

/// How a comparison's pairs are judged.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Test {
    /// Pairs are entered in order until the paired sequential test decides.
    Sequential(Sequential),
    /// Tests whether `a`'s expected win rate exceeds one half using all scheduled pairs.
    Baseline(Baseline),
}

/// A baseline comparison's parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Baseline {
    /// Sealed with the parameters so a change of estimator requires a new contest digest.
    method: BaselineMethod,
    /// Chance that some lower bound of the family is wrong.
    alpha: f64,
    /// The comparisons whose bounds must hold together, such as one strategy's baselines.
    family: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum BaselineMethod {
    Betting,
}

#[derive(Clone, Debug, Deserialize)]
struct Summary {
    schedule: Stated,
    pool: Pool,
    identity: Identity,
    inputs_sha256: String,
    executable_sha256: String,
    jobs: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
struct Stated {
    seed: u64,
    pairs: u64,
    strategies: [String; 2],
    limits: Limits,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Pool {
    date: String,
    decks: u64,
    sha256: String,
    restrictions_covered: bool,
}

/// A line of `pairs.jsonl`, as far as the judge reads it.
#[derive(Clone, Debug, Deserialize)]
struct Reported {
    pair: u64,
    engine_seed: String,
    games: [Game; 2],
}

#[derive(Clone, Debug, Deserialize)]
struct Game {
    seats: [Side; 2],
    end: String,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    winner: Option<Side>,
    responsible: Option<Responsible>,
    detail: Option<String>,
    diverged: Option<String>,
}

impl Game {
    fn attribution(&self) -> Result<Option<Responsible>, &'static str> {
        if self.end != "finished" && self.winner.is_some() {
            return Err("an unfinished game has a winner");
        }
        if self.diverged.is_some() || self.responsible == Some(Responsible::Engine) {
            return Ok(Some(Responsible::Engine));
        }
        match (self.end.as_str(), self.responsible) {
            ("finished" | "decision_limit" | "event_limit", None) => Ok(None),
            ("no_answer" | "rejected", Some(side)) => Ok(Some(side)),
            ("no_answer" | "rejected", None) => {
                Err("a missing or rejected answer needs a responsible party")
            }
            (_, Some(_)) => {
                Err("only a missing or rejected answer can be attributed to a strategy")
            }
            // The schedule attributes all other failures to the engine.
            (_, None) => Ok(Some(Responsible::Engine)),
        }
    }
}

/// A schedule's reports as the judge reads them.
#[derive(Clone, Debug)]
pub(super) struct ScheduleReport {
    summary: Summary,
    pairs: Vec<Reported>,
}

/// What a match counts as for strategy `a`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scored {
    Win,
    Draw,
    Loss,
    Halt,
}

impl ScheduleReport {
    /// Read the `summary.json` and `pairs.jsonl` a schedule wrote into `directory`.
    ///
    /// # Errors
    /// A file is missing or does not state a whole schedule.
    pub(super) fn read(directory: &Path) -> Result<Self, String> {
        let file = |name: &str| {
            let path = directory.join(name);
            read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))
        };
        Self::parse(&file("summary.json")?, &file("pairs.jsonl")?)
            .map_err(|error| format!("{}: {error}", directory.display()))
    }

    /// Read a schedule's summary and pair report.
    ///
    /// # Errors
    /// Either does not parse, or the pair report does not hold the schedule's pairing units
    /// in order.
    fn parse(summary: &str, pairs: &str) -> Result<Self, String> {
        let summary: Summary =
            serde_json::from_str(summary).map_err(|error| format!("summary.json: {error}"))?;
        if !is_digest(&summary.inputs_sha256) || !is_digest(&summary.executable_sha256) {
            return Err(
                "summary.json: expected SHA-256 digests for the inputs and executable".into(),
            );
        }
        let mut reported = Vec::new();
        for (text, pair) in pairs.lines().zip(0_u64..) {
            let mut line: Reported = serde_json::from_str(text)
                .map_err(|error| format!("pairs.jsonl pair {pair}: {error}"))?;
            if line.pair != pair || line.engine_seed != engine_seed(summary.schedule.seed, pair) {
                return Err(format!(
                    "pairs.jsonl: pair {pair} does not match its schedule position and seed"
                ));
            }
            for (game, seats) in line
                .games
                .iter_mut()
                .zip([[Side::A, Side::B], [Side::B, Side::A]])
            {
                if game.seats != seats {
                    return Err(format!(
                        "pairs.jsonl: pair {pair} must play both seat assignments in order"
                    ));
                }
                game.responsible = game
                    .attribution()
                    .map_err(|error| format!("pairs.jsonl pair {pair}: {error}"))?;
            }
            reported.push(line);
        }
        if u64::try_from(reported.len()).ok() != Some(summary.schedule.pairs) {
            return Err(format!(
                "pairs.jsonl does not hold the schedule's {} pairing units",
                summary.schedule.pairs
            ));
        }
        Ok(Self {
            summary,
            pairs: reported,
        })
    }
}

impl Unfinished {
    fn scored(self, game: &Game) -> Scored {
        match (game.responsible, game.end.as_str()) {
            (None, "finished") => match game.winner {
                Some(Side::A) => Scored::Win,
                Some(Side::B) => Scored::Loss,
                None => Scored::Draw,
            },
            (None, _) => match self.limit {
                Adjudication::Draw => Scored::Draw,
                Adjudication::Halt => Scored::Halt,
            },
            (Some(Responsible::A), _) => match self.strategy {
                Forfeit::Loss => Scored::Loss,
                Forfeit::Halt => Scored::Halt,
            },
            (Some(Responsible::B), _) => match self.strategy {
                Forfeit::Loss => Scored::Win,
                Forfeit::Halt => Scored::Halt,
            },
            (Some(Responsible::Engine), _) => Scored::Halt,
        }
    }
}

fn is_digest(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

impl Contest {
    /// Read and check a contest file.
    ///
    /// # Errors
    /// The file does not parse, names a pool by anything but the lowercase SHA-256 of its
    /// file, keeps the held-out pool for practice, has no comparison, repeats a name or the
    /// strategies and seed of a schedule, or states a test parameter out of range.
    pub(super) fn parse(text: &str) -> Result<Self, String> {
        let contest: Self =
            serde_json::from_str(text).map_err(|error| format!("contest: {error}"))?;
        let split = &contest.split;
        if !is_digest(&split.held_out) || !split.practice.iter().all(|pool| is_digest(pool)) {
            return Err("contest: name each pool by the lowercase SHA-256 of its file".into());
        }
        if split.practice.contains(&split.held_out) {
            return Err("contest: the held-out pool is also a practice pool".into());
        }
        if contest.budget.jobs == 0 || contest.comparisons.is_empty() {
            return Err("contest: budget.jobs and the comparisons must not be empty".into());
        }
        let (mut names, mut schedules) = (BTreeSet::new(), BTreeSet::new());
        let mut family_alphas = BTreeMap::new();
        for comparison in &contest.comparisons {
            let name = &comparison.name;
            let schedule = (&comparison.strategies, comparison.seed);
            if name.is_empty() || !names.insert(name) || !schedules.insert(schedule) {
                return Err(format!(
                    "contest: comparison {name:?} repeats a name, or strategies and a seed"
                ));
            }
            let probability = |value: f64| value > 0.0_f64 && value < 1.0_f64;
            let valid = match &comparison.test {
                Test::Sequential(sequential) => {
                    comparison.pairs > 0
                        && sequential.delta > 0.0_f64
                        && sequential.delta < 0.5_f64
                        && probability(sequential.alpha)
                        && probability(sequential.beta)
                }
                Test::Baseline(baseline) => {
                    if let Some(previous) =
                        family_alphas.insert(&baseline.family, baseline.alpha.to_bits())
                        && previous != baseline.alpha.to_bits()
                    {
                        return Err(format!(
                            "contest: baseline family {:?} must use one alpha",
                            baseline.family
                        ));
                    }
                    comparison.pairs > 1
                        && probability(baseline.alpha)
                        && !baseline.family.is_empty()
                }
            };
            if !valid {
                return Err(format!(
                    "contest: {name}: a sequential test takes pairs > 0, 0 < delta < 1/2 and \
                     alpha and beta in (0, 1); a baseline pairs > 1, alpha in (0, 1) and a family"
                ));
            }
        }
        Ok(contest)
    }

    /// Judge every comparison that one of `reports` answers.
    ///
    /// # Errors
    /// No report, a report played under another budget, on another pool, executable or
    /// inputs than the others, or answering no comparison or one another report answers.
    pub(super) fn judge(&self, reports: &[ScheduleReport]) -> Result<Judged, String> {
        let first = &reports.first().ok_or("stats: no schedule report")?.summary;
        let mut answered = BTreeMap::new();
        for report in reports {
            let summary = &report.summary;
            let stated = &summary.schedule;
            let shared = summary.identity == first.identity
                && summary.inputs_sha256 == first.inputs_sha256
                && summary.executable_sha256 == first.executable_sha256
                && summary.pool == first.pool;
            if !shared {
                return Err(
                    "stats: reports disagree on the pool, content identity, inputs or executable"
                        .into(),
                );
            }
            if summary.pool.sha256 != self.split.held_out
                || summary.jobs != self.budget.jobs
                || stated.limits != self.budget.limits
            {
                return Err(format!(
                    "stats: schedule seed {} was not played on the held-out pool under the budget",
                    stated.seed
                ));
            }
            let (index, comparison) = self
                .comparisons
                .iter()
                .enumerate()
                .find(|(_, comparison)| {
                    comparison.strategies == stated.strategies
                        && comparison.seed == stated.seed
                        && comparison.pairs == stated.pairs
                })
                .ok_or_else(|| {
                    format!(
                        "stats: schedule seed {} of {:?} is not a comparison of the contest",
                        stated.seed, stated.strategies
                    )
                })?;
            if answered.insert(index, report).is_some() {
                return Err(format!(
                    "stats: two reports answer comparison {}",
                    comparison.name
                ));
            }
        }
        let mut families = BTreeMap::<&str, usize>::new();
        for comparison in &self.comparisons {
            if let Test::Baseline(test) = &comparison.test {
                let size = families.entry(test.family.as_str()).or_default();
                *size = size.saturating_add(1);
            }
        }
        let verdicts = self
            .comparisons
            .iter()
            .enumerate()
            .map(|(index, comparison)| {
                let family = match &comparison.test {
                    Test::Baseline(test) => families.get(test.family.as_str()).copied(),
                    Test::Sequential(_) => None,
                };
                answered.get(&index).map_or_else(
                    || comparison.unplayed(),
                    |report| comparison.judge(report, self.unfinished, family.unwrap_or(1)),
                )
            })
            .collect();
        Ok(Judged {
            reports: json!({
                "pool": first.pool,
                "identity": first.identity,
                "inputs_sha256": first.inputs_sha256,
                "executable_sha256": first.executable_sha256,
            }),
            verdicts,
        })
    }
}

/// A contest's judgement.
#[derive(Clone, Debug)]
pub(super) struct Judged {
    /// What all the reports share: the pool, the inputs and the executable.
    pub(super) reports: Value,
    /// One per comparison, in the contest's order: its line in `stats.json` and its summary.
    pub(super) verdicts: Vec<(Value, String)>,
}

/// Matches won, drawn and lost by `a` over some pairs.
#[derive(Clone, Copy, Debug, Default, Serialize)]
struct Games {
    wins: u64,
    draws: u64,
    losses: u64,
    /// Matches included in this tally.
    of: u64,
}

impl Games {
    const fn finished(&mut self, winner: Option<Side>) {
        let count = match winner {
            Some(Side::A) => &mut self.wins,
            Some(Side::B) => &mut self.losses,
            None => &mut self.draws,
        };
        *count = count.saturating_add(1);
        self.of = self.of.saturating_add(1);
    }
}

/// The matches of `pairs` and the pairs by score, as counts of 0, 1/4, 1/2, 3/4 and 1.
fn tally(pairs: &[Pair]) -> (Games, Value) {
    let (mut wins, mut draws, mut scores) = (0_u64, 0_u64, [0_u64; 5]);
    for pair in pairs {
        wins = wins.saturating_add(u64::from(pair.wins));
        draws = draws.saturating_add(u64::from(pair.draws));
        if let Some(count) = scores.get_mut(usize::from(pair.quarters())) {
            *count = count.saturating_add(1);
        }
    }
    let of = u64::try_from(pairs.len())
        .unwrap_or(u64::MAX)
        .saturating_mul(2);
    let losses = of.saturating_sub(wins).saturating_sub(draws);
    let [none, quarter, half, three, all] = scores;
    (
        Games {
            wins,
            draws,
            losses,
            of,
        },
        json!({"0": none, "1/4": quarter, "1/2": half, "3/4": three, "1": all}),
    )
}

/// A schedule's matches as a contest scores them.
struct Scoring {
    /// The pairs before the first that has a match that halts the comparison.
    entered: Vec<Pair>,
    raw_games: Games,
    /// That pair and match.
    halt: Option<(u64, usize)>,
    /// Every match that reached no rules result or did not replay, with how it was scored.
    unfinished: Vec<Value>,
}

impl ScheduleReport {
    /// Score every match and enter the pairs in order up to the first that halts.
    fn scoring(&self, policy: Unfinished) -> Scoring {
        let mut entered = Vec::new();
        let mut raw_games = Games::default();
        let mut halt = None;
        let mut unfinished = Vec::new();
        for line in &self.pairs {
            let mut pair = Pair::default();
            let mut halted = None;
            for (index, game) in line.games.iter().enumerate() {
                if game.end == "finished" {
                    raw_games.finished(game.winner);
                }
                let scored = policy.scored(game);
                match scored {
                    Scored::Win => pair.wins = pair.wins.saturating_add(1),
                    Scored::Draw => pair.draws = pair.draws.saturating_add(1),
                    Scored::Loss => {}
                    Scored::Halt => {
                        halted.get_or_insert(index);
                    }
                }
                if game.end != "finished" || game.responsible.is_some() {
                    let counted = match scored {
                        Scored::Win => "a",
                        Scored::Draw => "draw",
                        Scored::Loss => "b",
                        Scored::Halt => "halt",
                    };
                    let detail = game.diverged.as_ref().or(game.detail.as_ref());
                    unfinished.push(json!({"pair": line.pair, "game": index, "end": game.end,
                        "responsible": game.responsible, "detail": detail, "scored": counted}));
                }
            }
            match (halt.is_some(), halted) {
                (true, _) => {}
                (false, Some(game)) => halt = Some((line.pair, game)),
                (false, None) => entered.push(pair),
            }
        }
        Scoring {
            entered,
            raw_games,
            halt,
            unfinished,
        }
    }
}

impl Comparison {
    fn unplayed(&self) -> (Value, String) {
        let mut line = json!(self);
        if let Some(fields) = line.as_object_mut() {
            fields.insert("decision".into(), json!("not_run"));
        }
        (line, format!("{}: not run", self.name))
    }

    fn judge(&self, report: &ScheduleReport, policy: Unfinished, family: usize) -> (Value, String) {
        let Scoring {
            entered,
            raw_games,
            halt,
            unfinished,
        } = report.scoring(policy);
        let mut fields = serde_json::Map::new();
        let mut put = |extra: Value| {
            if let Value::Object(extra) = extra {
                fields.extend(extra);
            }
        };
        put(json!(self));
        let (decision, used, summary) = match &self.test {
            Test::Sequential(test) => {
                let tested = test.run(&entered);
                let decision = match (tested.decision, halt) {
                    (Some(Decision::ABetter), _) => "a_better",
                    (Some(Decision::BBetter), _) => "b_better",
                    (Some(Decision::NoDifference), _) => "no_difference",
                    (None, Some(_)) => "halted",
                    (None, None) => "inconclusive",
                };
                put(json!({"score": tested.score, "interval": tested.interval,
                    "evidence": tested.evidence, "thresholds": test.thresholds()}));
                let [low, high] = tested.interval;
                let summary = tested.score.map_or_else(String::new, |score| {
                    format!("; score {score:.3}, confidence sequence {low:.3}-{high:.3}")
                });
                let used = entered.get(..tested.pairs).unwrap_or(&entered);
                (decision, used, summary)
            }
            Test::Baseline(test)
                if halt.is_none()
                    && let Some(compared) = fixed(&entered, test.alpha, family) =>
            {
                let [low, high] = compared.interval;
                let summary = format!(
                    "; win rate {:.3}, lower bound {:.3} at {:.4}; score {:.3}, interval \
                     {low:.3}-{high:.3}",
                    compared.win_rate, compared.lower_bound, compared.level, compared.score
                );
                put(json!(compared));
                put(json!({"family_size": family}));
                let decision = if compared.lower_bound > 0.5_f64 && compared.win_rate > 0.5_f64 {
                    "pass"
                } else {
                    "fail"
                };
                (decision, entered.as_slice(), summary)
            }
            Test::Baseline(_) => ("halted", entered.as_slice(), String::new()),
        };
        let (games, scores) = tally(used);
        let played = report.pairs.len();
        put(
            json!({"decision": decision, "played": played, "entered": used.len(),
            "games": games, "raw_games": raw_games, "pair_scores": scores, "unfinished": unfinished}),
        );
        let at = match (halt, decision) {
            (Some((pair, game)), "halted") => {
                put(json!({"halt": {"pair": pair, "game": game}}));
                format!(" at pair {pair} game {game}")
            }
            _ => String::new(),
        };
        let text = format!(
            "{}: {decision}{at} after {} of {played} pairs; scored W/D/L {}/{}/{} of {}; \
             rules W/D/L {}/{}/{} of {} finished matches{summary}",
            self.name,
            used.len(),
            games.wins,
            games.draws,
            games.losses,
            games.of,
            raw_games.wins,
            raw_games.draws,
            raw_games.losses,
            raw_games.of,
        );
        (Value::Object(fields), text)
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::default_numeric_fallback,
        reason = "synthetic reports are literal JSON"
    )]

    use super::{Contest, ScheduleReport, engine_seed};
    use core::iter::repeat_with;
    use serde_json::{Value, json};

    const HELD_OUT: &str = "1111111111111111111111111111111111111111111111111111111111111111";
    const PRACTICE: &str = "2222222222222222222222222222222222222222222222222222222222222222";

    fn contest(unfinished: &Value) -> Value {
        json!({
            "split": {"held_out": HELD_OUT, "practice": [PRACTICE]},
            "budget": {"jobs": 4, "limits": {"decisions": 3000, "events": 2000}},
            "unfinished": unfinished,
            "comparisons": [
                {"name": "x-y", "strategies": ["x", "y"], "seed": 1, "pairs": 3,
                    "test": {"sequential": {"delta": 0.05, "alpha": 0.05, "beta": 0.05}}},
                {"name": "x-random", "strategies": ["x", "random"], "seed": 2, "pairs": 4,
                    "test": {"baseline": {"method": "betting", "alpha": 0.05, "family": "x"}}},
                {"name": "x-basic", "strategies": ["x", "basic"], "seed": 3, "pairs": 4,
                    "test": {"baseline": {"method": "betting", "alpha": 0.05, "family": "x"}}},
                {"name": "x-x", "strategies": ["x", "x"], "seed": 4, "pairs": 4,
                    "test": {"sequential": {"delta": 0.05, "alpha": 0.05, "beta": 0.05}}}
            ]
        })
    }

    fn forfeits() -> Value {
        json!({"strategy": "loss", "limit": "draw"})
    }

    fn summary(seed: u64, strategies: [&str; 2], pairs: usize) -> Value {
        let content = json!({"id": "content", "sha256": PRACTICE});
        json!({
            "schedule": {"seed": seed, "pairs": pairs, "strategies": strategies,
                "limits": {"decisions": 3000, "events": 2000}},
            "pool": {"date": "2026-12-06", "decks": 2, "sha256": HELD_OUT,
                "restrictions_covered": true},
            "identity": {"engine": content, "snapshot": content, "programs": content,
                "rules": content, "region": "jp"},
            "inputs_sha256": PRACTICE, "executable_sha256": HELD_OUT,
            "jobs": 4
        })
    }

    fn pair_line(seed: u64, pair: u64, mut games: [Value; 2]) -> Value {
        games[0]["seats"] = json!(["a", "b"]);
        games[1]["seats"] = json!(["b", "a"]);
        json!({"pair": pair, "engine_seed": engine_seed(seed, pair), "games": games})
    }

    fn lines(seed: u64, games: &[[Value; 2]]) -> String {
        let lines: Vec<_> = games
            .iter()
            .zip(0_u64..)
            .map(|(games, pair)| pair_line(seed, pair, games.clone()).to_string())
            .collect();
        lines.join("\n")
    }

    fn report(seed: u64, strategies: [&str; 2], games: &[[Value; 2]]) -> ScheduleReport {
        ScheduleReport::parse(
            &summary(seed, strategies, games.len()).to_string(),
            &lines(seed, games),
        )
        .unwrap()
    }

    fn won(winner: Option<&str>) -> Value {
        json!({"end": "finished", "winner": winner})
    }

    fn failed(end: &str, responsible: Option<&str>) -> Value {
        let mut game = json!({"end": end, "winner": null, "detail": "why"});
        if let Some(responsible) = responsible {
            game["responsible"] = json!(responsible);
        }
        game
    }

    fn judged(contest: &Value, reports: &[ScheduleReport]) -> Vec<Value> {
        let contest = Contest::parse(&contest.to_string()).unwrap();
        let judged = contest.judge(reports).unwrap();
        judged.verdicts.into_iter().map(|(line, _)| line).collect()
    }

    #[test]
    fn a_contest_that_does_not_split_its_pools_or_repeats_itself_is_refused() {
        let valid = contest(&forfeits());
        Contest::parse(&valid.to_string()).unwrap();
        let changes: [&[(&str, Value)]; 7] = [
            &[("/split/practice/0", json!(HELD_OUT))],
            &[("/split/held_out", json!("pool.jsonl"))],
            &[("/comparisons/1/name", json!("x-y"))],
            // The same strategies on the same seed would play the same pairs again.
            &[
                ("/comparisons/1/strategies", json!(["x", "y"])),
                ("/comparisons/1/seed", json!(1)),
            ],
            &[("/comparisons/0/test/sequential/delta", json!(0.5))],
            &[("/comparisons/1/pairs", json!(1))],
            &[("/comparisons/2/test/baseline/alpha", json!(0.1))],
        ];
        for change in changes {
            let mut edited = valid.clone();
            for (pointer, value) in change {
                *edited.pointer_mut(pointer).unwrap() = value.clone();
            }
            Contest::parse(&edited.to_string()).unwrap_err();
        }
        let mut old = valid.clone();
        old["comparisons"][1]["test"]["baseline"]
            .as_object_mut()
            .unwrap()
            .remove("method")
            .unwrap();
        Contest::parse(&old.to_string()).unwrap_err();
        let mut unknown = valid;
        unknown["budget"]["threads"] = json!(4);
        Contest::parse(&unknown.to_string()).unwrap_err();
    }

    #[test]
    fn unfinished_matches_are_scored_as_the_contest_states_and_listed_apart() {
        // Forfeits and limit draws give the adjudicated tally a larger denominator.
        let games = [
            [won(Some("a")), won(Some("a"))],
            [won(None), won(Some("a"))],
            [failed("no_answer", Some("b")), won(Some("b"))],
            [
                failed("decision_limit", None),
                failed("rejected", Some("a")),
            ],
        ];
        let reports = [report(2, ["x", "random"], &games)];
        let lines = judged(&contest(&forfeits()), &reports);
        let baseline = &lines[1];
        assert_eq!(
            baseline["games"],
            json!({"wins": 4, "draws": 2, "losses": 2, "of": 8})
        );
        assert_eq!(
            baseline["raw_games"],
            json!({"wins": 3, "draws": 1, "losses": 1, "of": 5})
        );
        assert_eq!(
            baseline["pair_scores"],
            json!({"0": 0, "1/4": 1, "1/2": 1, "3/4": 1, "1": 1})
        );
        let listed: Vec<Value> = baseline["unfinished"]
            .as_array()
            .unwrap()
            .iter()
            .map(|game| {
                json!([
                    game["pair"],
                    game["game"],
                    game["responsible"],
                    game["scored"]
                ])
            })
            .collect();
        assert_eq!(
            listed,
            [
                json!([2, 0, "b", "a"]),
                json!([3, 0, null, "draw"]),
                json!([3, 1, "a", "b"])
            ]
        );
        // Wins of 1, 1/2, 1/2 and 0 do not show more than half.
        assert_eq!(baseline["win_rate"], 0.5);
        assert_eq!(baseline["family_size"], 2);
        assert_eq!(baseline["decision"], "fail");
        assert_eq!(lines[0]["decision"], "not_run");

        // A contest that halts on a strategy's failure stops entering pairs there.
        let strict = judged(
            &contest(&json!({"strategy": "halt", "limit": "draw"})),
            &reports,
        );
        assert_eq!(strict[1]["decision"], "halted");
        assert_eq!(strict[1]["entered"], 2);
        assert_eq!(strict[1]["halt"], json!({"pair": 2, "game": 0}));
        assert!(strict[1].get("lower_bound").is_none());
        assert!(strict[1].get("interval").is_none());
    }

    #[test]
    fn a_baseline_fails_at_half_wins_even_when_the_lower_bound_exceeds_half() {
        // Opening sweeps shrink the variance estimate, so they carry larger bets than the
        // closing pairs; those draws lift the score above half but not the win rate.
        let mut games = vec![[won(Some("a")), won(Some("a"))]; 100];
        games.resize(200, [won(None), won(Some("b"))]);
        let mut rules = contest(&forfeits());
        rules["comparisons"][1]["pairs"] = json!(games.len());
        let results = judged(&rules, &[report(2, ["x", "random"], &games)]);
        let baseline = &results[1];

        assert_eq!(baseline["win_rate"], 0.5);
        assert_eq!(baseline["score"], 0.625);
        assert!(baseline["lower_bound"].as_f64().unwrap() > 0.5);
        assert_eq!(baseline["decision"], "fail");
    }

    #[test]
    fn an_engine_failure_halts_a_sequential_comparison_and_the_cap_leaves_it_inconclusive() {
        let fine = [won(Some("a")), won(Some("b"))];
        let faulted = [won(Some("a")), failed("engine_fault", None)];
        let halted = judged(
            &contest(&forfeits()),
            &[report(
                1,
                ["x", "y"],
                &[fine.clone(), faulted, fine.clone()],
            )],
        );
        assert_eq!(halted[0]["decision"], "halted");
        assert_eq!(
            (&halted[0]["entered"], &halted[0]["played"]),
            (&json!(1), &json!(3))
        );
        assert_eq!(halted[0]["halt"], json!({"pair": 1, "game": 1}));
        assert_eq!(halted[0]["unfinished"][0]["scored"], "halt");
        assert_eq!(halted[0]["unfinished"][0]["responsible"], "engine");

        let capped = judged(
            &contest(&forfeits()),
            &[report(1, ["x", "y"], &[fine.clone(), fine.clone(), fine])],
        );
        assert_eq!(capped[0]["decision"], "inconclusive");
        assert_eq!(capped[0]["entered"], 3);
        assert!(capped[0].get("halt").is_none());
    }

    #[test]
    fn a_replay_disagreement_is_listed_even_after_a_self_play_decision() {
        let drawn = [won(None), won(None)];
        let mut games = vec![drawn; 200];
        games[199][0] = json!({"end":"finished", "winner":"a", "diverged":"another board"});
        let mut rules = contest(&forfeits());
        rules["comparisons"][3]["pairs"] = json!(200);
        let results = judged(&rules, &[report(4, ["x", "x"], &games)]);
        let judged = &results[3];
        assert_eq!(judged["decision"], "no_difference");
        assert!(judged["entered"].as_u64().unwrap() < 199);
        assert_eq!(judged["games"]["wins"], 0);
        assert_eq!(
            judged["raw_games"],
            json!({"wins":1, "draws":399, "losses":0, "of":400})
        );
        assert_eq!(
            judged["unfinished"],
            json!([{"pair":199, "game":0, "end":"finished",
            "responsible":"engine", "detail":"another board", "scored":"halt"}])
        );
    }

    #[test]
    fn only_complete_scheduled_pairs_with_explicit_results_can_be_judged() {
        let header = summary(1, ["x", "y"], 1).to_string();
        let valid = pair_line(1, 0, [won(Some("a")), won(None)]);
        let mut missing_game = valid.clone();
        missing_game["games"].as_array_mut().unwrap().pop().unwrap();
        let mut repeated_game = valid.clone();
        repeated_game["games"][1] = repeated_game["games"][0].clone();
        let mut missing_winner = valid;
        missing_winner["games"][0]
            .as_object_mut()
            .unwrap()
            .remove("winner")
            .unwrap();
        let other_pair = pair_line(1, 1, [won(None), won(None)]);
        let other_seed = pair_line(2, 0, [won(None), won(None)]);
        for invalid in [
            missing_game,
            repeated_game,
            missing_winner,
            other_pair,
            other_seed,
        ] {
            ScheduleReport::parse(&header, &invalid.to_string()).unwrap_err();
        }
        ScheduleReport::parse(&header, "").unwrap_err();
        let missing_blame = pair_line(1, 0, [failed("rejected", None), won(None)]);
        ScheduleReport::parse(&header, &missing_blame.to_string()).unwrap_err();
    }

    #[test]
    fn every_report_must_answer_one_comparison_on_the_held_out_pool_with_one_executable() {
        let contest = Contest::parse(&contest(&forfeits()).to_string()).unwrap();
        let games: Vec<[Value; 2]> = repeat_with(|| [won(Some("a")), won(Some("b"))])
            .take(4)
            .collect();
        let answered = report(2, ["x", "random"], &games);
        let changed = |pointer: &str, value: Value| {
            let mut header = summary(3, ["x", "basic"], games.len());
            *header.pointer_mut(pointer).unwrap() = value;
            ScheduleReport::parse(&header.to_string(), &lines(3, &games)).unwrap()
        };
        for reports in [
            vec![changed("/pool/sha256", json!(PRACTICE))],
            vec![changed("/jobs", json!(2))],
            vec![changed("/schedule/limits/events", json!(42))],
            vec![answered.clone(), answered.clone()],
            vec![report(9, ["x", "random"], &games)],
            vec![
                answered.clone(),
                changed("/executable_sha256", json!(PRACTICE)),
            ],
            vec![answered.clone(), changed("/inputs_sha256", json!(HELD_OUT))],
            vec![answered.clone(), changed("/pool/decks", json!(3))],
            vec![answered, changed("/identity/region", json!("en"))],
        ] {
            contest.judge(&reports).unwrap_err();
        }
    }
}
