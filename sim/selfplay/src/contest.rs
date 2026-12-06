//! A contest: the comparisons that judge strategies, sealed before they are developed.
//!
//! One file states each comparison's schedule and test, the data split, the compute budget
//! and how unfinished matches score; its SHA-256 is published before development starts.
//!
//! The judge reads the reports of the schedules a contest's comparisons were played as,
//! checks each against the comparison it answers and recomputes every figure from the pair
//! reports alone.

use crate::play::Limits;
use crate::schedule::{Responsible, Side};
use crate::strength::{Decision, Pair, Sequential, fixed};
use alloc::collections::{BTreeMap, BTreeSet};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs::read_to_string;
use std::path::Path;

/// A contest file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contest {
    /// The pool the comparisons are played on and the pools strategies are developed on.
    pub split: Split,
    /// What every comparison is played under.
    pub budget: Budget,
    /// How a match that reached no rules result is scored.
    pub unfinished: Unfinished,
    /// The comparisons, each played as one schedule.
    pub comparisons: Vec<Comparison>,
}

/// The data split, each pool named by the SHA-256 of its file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Split {
    /// The pool every comparison is played on, kept from development.
    pub held_out: String,
    /// The pools strategies may be developed and tuned on.
    pub practice: Vec<String>,
}

/// The compute every comparison is played under.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Budget {
    /// Threads playing each schedule.
    pub jobs: usize,
    /// Count-based stops of every match.
    pub limits: Limits,
}

/// The scoring of matches that reached no rules result. A match the authority, the host or
/// the tool failed always halts its comparison: it is investigated, fixed and played again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unfinished {
    /// A match whose strategy gave no answer, or answers the authority refused.
    pub strategy: Forfeit,
    /// A match a count limit stopped.
    pub limit: Adjudication,
}

/// What a strategy's failure in a match counts as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Forfeit {
    /// The strategy at fault loses the match.
    Loss,
    /// The comparison halts there.
    Halt,
}

/// What a match a count limit stopped counts as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Adjudication {
    /// A draw.
    Draw,
    /// The comparison halts there.
    Halt,
}

/// One comparison: a schedule of the two strategies on the held-out pool and its test.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Comparison {
    /// Unique in the contest.
    pub name: String,
    /// The schedule's strategies, `a` then `b`, as a schedule names them.
    pub strategies: [String; 2],
    /// The schedule's seed.
    pub seed: u64,
    /// The schedule's pairing units: the sequential test's cap, or a baseline's sample.
    pub pairs: u64,
    /// How the pairs are judged.
    pub test: Test,
}

/// How a comparison's pairs are judged.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Test {
    /// Pairs are entered in order until the paired sequential test decides.
    Sequential(Sequential),
    /// Strategy `a` must win more than half of its matches against a baseline, shown by a
    /// lower bound over all the pairs.
    Baseline(Baseline),
}

/// A baseline comparison's parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Baseline {
    /// Chance that some lower bound of the family is wrong.
    pub alpha: f64,
    /// The comparisons whose bounds must hold together, such as one strategy's baselines.
    pub family: String,
}

/// What a schedule report states about how it was played.
#[derive(Clone, Debug, Deserialize)]
struct Summary {
    schedule: Stated,
    pool: Pool,
    identity: Value,
    inputs_sha256: String,
    executable_sha256: String,
    jobs: usize,
}

/// A schedule file as a report states it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
struct Stated {
    seed: u64,
    pairs: u64,
    strategies: [String; 2],
    limits: Limits,
}

/// The pool a schedule was played on.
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
    games: [Game; 2],
}

/// A match of a pair line.
#[derive(Clone, Debug, Deserialize)]
struct Game {
    end: String,
    winner: Option<Side>,
    responsible: Option<Responsible>,
    detail: Option<String>,
    diverged: Option<String>,
}

/// A schedule's reports as the judge reads them.
#[derive(Clone, Debug)]
pub struct ScheduleReport {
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
    pub fn read(directory: &Path) -> Result<Self, String> {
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
    pub fn parse(summary: &str, pairs: &str) -> Result<Self, String> {
        let summary: Summary =
            serde_json::from_str(summary).map_err(|error| format!("summary.json: {error}"))?;
        let pairs = pairs
            .lines()
            .map(serde_json::from_str)
            .collect::<Result<Vec<Reported>, _>>()
            .map_err(|error| format!("pairs.jsonl: {error}"))?;
        let ordered = pairs
            .iter()
            .zip(0_u64..)
            .all(|(line, pair)| line.pair == pair);
        if !ordered || u64::try_from(pairs.len()).ok() != Some(summary.schedule.pairs) {
            return Err(format!(
                "pairs.jsonl does not hold the schedule's {} pairing units in order",
                summary.schedule.pairs
            ));
        }
        Ok(Self { summary, pairs })
    }
}

impl Unfinished {
    /// What a match counts as for strategy `a`.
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
    pub fn parse(text: &str) -> Result<Self, String> {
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
    pub fn judge(&self, reports: &[ScheduleReport]) -> Result<Judged, String> {
        let first = &reports.first().ok_or("stats: no schedule report")?.summary;
        let mut answered = BTreeMap::new();
        for report in reports {
            let summary = &report.summary;
            let stated = &summary.schedule;
            let shared = summary.identity == first.identity
                && summary.inputs_sha256 == first.inputs_sha256
                && summary.executable_sha256 == first.executable_sha256;
            if !shared {
                return Err(
                    "stats: the reports were not all played by one executable on one input".into(),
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
        let mut families = BTreeMap::<&str, u32>::new();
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
pub struct Judged {
    /// What all the reports share: the pool, the inputs and the executable.
    pub reports: Value,
    /// One per comparison, in the contest's order: its line in `stats.json` and its summary.
    pub verdicts: Vec<(Value, String)>,
}

/// Matches won, drawn and lost by `a` over some pairs.
#[derive(Clone, Copy, Debug, Default, Serialize)]
struct Games {
    wins: u64,
    draws: u64,
    losses: u64,
    /// Twice the pairs.
    of: u64,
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
    /// That pair and match.
    halt: Option<(u64, usize)>,
    /// Every match that reached no rules result or did not replay, with how it was scored.
    unfinished: Vec<Value>,
}

impl ScheduleReport {
    /// Score every match and enter the pairs in order up to the first that halts.
    fn scoring(&self, policy: Unfinished) -> Scoring {
        let mut entered = Vec::new();
        let mut halt = None;
        let mut unfinished = Vec::new();
        for line in &self.pairs {
            let mut pair = Pair::default();
            let mut halted = None;
            for (index, game) in line.games.iter().enumerate() {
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
                    let detail = game.detail.as_ref().or(game.diverged.as_ref());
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

    /// Test the pairs `report` entered under `policy`.
    fn judge(&self, report: &ScheduleReport, policy: Unfinished, family: u32) -> (Value, String) {
        let Scoring {
            entered,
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
            Test::Baseline(test) => match (halt, fixed(&entered, test.alpha, family)) {
                (None, Some(compared)) => {
                    let [low, high] = compared.interval;
                    let summary = format!(
                        "; win rate {:.3}, lower bound {:.3} at {:.4}; score {:.3}, interval \
                         {low:.3}-{high:.3}",
                        compared.win_rate, compared.lower_bound, compared.level, compared.score
                    );
                    put(json!(compared));
                    put(json!({"family_size": family}));
                    let decision = if compared.lower_bound > 0.5_f64 {
                        "pass"
                    } else {
                        "fail"
                    };
                    (decision, entered.as_slice(), summary)
                }
                _ => ("halted", entered.as_slice(), String::new()),
            },
        };
        let (games, scores) = tally(used);
        let played = report.pairs.len();
        put(
            json!({"decision": decision, "played": played, "entered": used.len(),
            "games": games, "pair_scores": scores, "unfinished": unfinished}),
        );
        let at = match (halt, decision) {
            (Some((pair, game)), "halted") => {
                put(json!({"halt": {"pair": pair, "game": game}}));
                format!(" at pair {pair} game {game}")
            }
            _ => String::new(),
        };
        let text = format!(
            "{}: {decision}{at} after {} of {played} pairs; a won {}, drew {}, lost {} of {} \
             matches{summary}",
            self.name,
            used.len(),
            games.wins,
            games.draws,
            games.losses,
            games.of,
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

    use super::{Contest, ScheduleReport};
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
                    "test": {"baseline": {"alpha": 0.05, "family": "x"}}},
                {"name": "x-basic", "strategies": ["x", "basic"], "seed": 3, "pairs": 4,
                    "test": {"baseline": {"alpha": 0.05, "family": "x"}}},
                {"name": "x-x", "strategies": ["x", "x"], "seed": 4, "pairs": 4,
                    "test": {"sequential": {"delta": 0.05, "alpha": 0.05, "beta": 0.05}}}
            ]
        })
    }

    fn forfeits() -> Value {
        json!({"strategy": "loss", "limit": "draw"})
    }

    /// A schedule report of `games`, `a`'s strategy first, played as the contest states.
    fn report(seed: u64, strategies: [&str; 2], games: &[[Value; 2]]) -> ScheduleReport {
        let summary = json!({
            "schedule": {"seed": seed, "pairs": games.len(), "strategies": strategies,
                "limits": {"decisions": 3000, "events": 2000}},
            "pool": {"date": "2026-12-06", "decks": 2, "sha256": HELD_OUT,
                "restrictions_covered": true},
            "identity": {"engine": "e"}, "inputs_sha256": "i", "executable_sha256": "x",
            "jobs": 4
        });
        let lines: Vec<String> = games
            .iter()
            .enumerate()
            .map(|(pair, games)| json!({"pair": pair, "games": games}).to_string())
            .collect();
        ScheduleReport::parse(&summary.to_string(), &lines.join("\n")).unwrap()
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
            &[("/budget/threads", json!(4))],
        ];
        for change in changes {
            let mut edited = valid.clone();
            for (pointer, value) in change {
                match edited.pointer_mut(pointer) {
                    Some(field) => *field = value.clone(),
                    None => edited["budget"]["threads"] = value.clone(),
                }
            }
            Contest::parse(&edited.to_string()).unwrap_err();
        }
    }

    #[test]
    fn unfinished_matches_are_scored_as_the_contest_states_and_listed_apart() {
        let games = [
            [won(Some("a")), won(Some("a"))],
            [won(None), won(Some("a"))],
            // `b` gave no answer; then `a` lost on the rules.
            [failed("no_answer", Some("b")), won(Some("b"))],
            // A count limit stopped the first match; `a`'s answer was refused in the second.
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
    }

    #[test]
    fn an_engine_failure_halts_a_sequential_comparison_and_the_cap_leaves_it_inconclusive() {
        let fine = [won(Some("a")), won(Some("b"))];
        let faulted = [won(Some("a")), failed("engine_fault", Some("engine"))];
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

        let capped = judged(
            &contest(&forfeits()),
            &[report(1, ["x", "y"], &[fine.clone(), fine.clone(), fine])],
        );
        assert_eq!(capped[0]["decision"], "inconclusive");
        assert_eq!(capped[0]["entered"], 3);
        assert!(capped[0].get("halt").is_none());
    }

    #[test]
    fn every_report_must_answer_one_comparison_on_the_held_out_pool_with_one_executable() {
        let contest = Contest::parse(&contest(&forfeits()).to_string()).unwrap();
        let games: Vec<[Value; 2]> = repeat_with(|| [won(Some("a")), won(Some("b"))])
            .take(4)
            .collect();
        let answered = report(2, ["x", "random"], &games);
        let mut other_pool = answered.clone();
        other_pool.summary.pool.sha256 = PRACTICE.to_owned();
        let mut other_build = report(3, ["x", "basic"], &games);
        other_build.summary.executable_sha256 = "z".to_owned();
        for reports in [
            vec![other_pool],
            vec![answered.clone(), answered.clone()],
            vec![report(9, ["x", "random"], &games)],
            vec![answered, other_build],
        ] {
            contest.judge(&reports).unwrap_err();
        }
    }
}
