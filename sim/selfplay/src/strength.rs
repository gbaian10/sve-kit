//! Strength statistics over pair scores: the paired sequential test that compares two
//! strategies, and the fixed-sample bounds that compare one with a baseline.
//!
//! A pair score is strategy `a`'s mean score over the two matches of a pairing unit. Units
//! are drawn independently, so their scores are independent draws from one distribution on
//! [0, 1]; neither the test nor its interval assumes anything else about that distribution.

#![expect(clippy::float_arithmetic, reason = "statistics on pair scores")]

use core::f64::consts::LN_2;
use serde::{Deserialize, Serialize};

/// The most a bet may stake of the capital on one pair, so that no single pair can more
/// than halve the evidence.
const MAX_STAKE: f64 = 0.5;

/// Enough halvings to reach adjacent binary64 values around the decision boundary at 1/2.
const BISECTIONS: usize = 60;

/// Strategy `a`'s results in the two matches of a pairing unit; it lost the others.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Pair {
    /// Matches `a` won.
    pub(super) wins: u8,
    /// Matches drawn.
    pub(super) draws: u8,
}

impl Pair {
    /// The pair score in quarters: 0 for two losses up to 4 for two wins.
    #[must_use]
    pub(super) const fn quarters(self) -> u8 {
        self.wins.saturating_mul(2).saturating_add(self.draws)
    }

    fn score(self) -> f64 {
        f64::from(self.quarters()) / 4.0
    }

    fn win_share(self) -> f64 {
        f64::from(self.wins) / 2.0
    }
}

/// The parameters of a paired sequential test.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Sequential {
    /// The smallest difference that matters: `a` is meaningfully better when its expected
    /// pair score is at least 1/2 + `delta`.
    pub(super) delta: f64,
    /// Chance of declaring a better strategy when the two are equal, split between the two
    /// directions; the interval is at level 1 − `alpha`.
    pub(super) alpha: f64,
    /// Chance of declaring no difference when one is better by `delta` or more.
    pub(super) beta: f64,
}

/// What a sequential test decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Decision {
    /// Strategy `a` scores more than 1/2.
    ABetter,
    /// Strategy `b` does.
    BBetter,
    /// Neither is better by `delta` or more.
    NoDifference,
}

/// The natural logarithms of the four e-values the decisions are read from. Each is the
/// capital of a bet against one hypothesis that cannot gain in expectation while that
/// hypothesis holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[expect(
    clippy::struct_field_names,
    reason = "the keys identify the four hypotheses in stats.json"
)]
pub(super) struct Evidence {
    /// Against an expected pair score of at most 1/2.
    a_better: f64,
    /// Against at least 1/2.
    b_better: f64,
    /// Against at least 1/2 + `delta`.
    not_a_better: f64,
    /// Against at most 1/2 − `delta`.
    not_b_better: f64,
}

/// A sequential test run over pair scores in pair order.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub(super) struct Tested {
    /// The first decision reached, if any.
    pub(super) decision: Option<Decision>,
    /// Pairs entered: up to and including the one that decided, otherwise all.
    pub(super) pairs: usize,
    /// `a`'s mean pair score over them; `None` before the first pair.
    pub(super) score: Option<f64>,
    /// The evidence after the last pair entered.
    pub(super) evidence: Evidence,
    /// The confidence sequence for `a`'s expected pair score after the last pair entered:
    /// valid at level 1 − `alpha` at whatever pair the test stopped.
    pub(super) interval: [f64; 2],
}

/// The natural logarithms of the capital multiples the decisions take.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub(super) struct Thresholds {
    /// 2 / `alpha`: a better strategy, `alpha` split between the two directions.
    better: f64,
    /// 1 / `beta`: no difference.
    no_difference: f64,
}

/// The running estimates a bet is sized from: the mean and variance of the scores so far,
/// each starting from one pseudo-score at 1/2 with variance 1/4.
#[derive(Clone, Copy, Debug, Default)]
struct Estimate {
    count: f64,
    sum: f64,
    squares: f64,
}

impl Estimate {
    fn variance(&self) -> f64 {
        (0.25_f64 + self.squares) / (self.count + 1.0_f64)
    }

    fn add(&mut self, score: f64) {
        self.count += 1.0_f64;
        self.sum += score;
        let mean = (0.5_f64 + self.sum) / (self.count + 1.0_f64);
        self.squares += (score - mean).powi(2);
    }
}

/// Log factor of a bet that the expected score exceeds `mean`.
fn up(bet: f64, score: f64, mean: f64) -> f64 {
    (bet.min(MAX_STAKE / mean) * (score - mean)).ln_1p()
}

/// Log factor of a bet that it falls short of `mean`.
fn down(bet: f64, score: f64, mean: f64) -> f64 {
    (-bet.min(MAX_STAKE / (1.0 - mean)) * (score - mean)).ln_1p()
}

impl Sequential {
    /// The decisions' thresholds.
    #[must_use]
    pub(super) fn thresholds(&self) -> Thresholds {
        Thresholds {
            better: LN_2 - self.alpha.ln(),
            no_difference: -self.beta.ln(),
        }
    }

    /// Enter `pairs` in order until a decision is reached.
    ///
    /// Only past scores may size the next bet for the capital to remain a test supermartingale.
    #[must_use]
    pub(super) fn run(&self, pairs: &[Pair]) -> Tested {
        let (lower, upper) = (0.5_f64 - self.delta, 0.5_f64 + self.delta);
        let Thresholds {
            better,
            no_difference: equal,
        } = self.thresholds();
        let mut estimate = Estimate::default();
        let mut evidence = Evidence::default();
        let mut bets = Vec::new();
        let mut decision = None;
        for pair in pairs {
            let score = pair.score();
            let bet = self.delta / self.delta.mul_add(self.delta, estimate.variance());
            bets.push((score, bet));
            evidence.a_better += up(bet, score, 0.5);
            evidence.b_better += down(bet, score, 0.5);
            evidence.not_a_better += down(bet, score, upper);
            evidence.not_b_better += up(bet, score, lower);
            estimate.add(score);
            decision = if evidence.a_better >= better {
                Some(Decision::ABetter)
            } else if evidence.b_better >= better {
                Some(Decision::BBetter)
            } else if evidence.not_a_better >= equal && evidence.not_b_better >= equal {
                Some(Decision::NoDifference)
            } else {
                None
            };
            if decision.is_some() {
                break;
            }
        }
        Tested {
            decision,
            pairs: bets.len(),
            score: (estimate.count > 0.0_f64).then(|| estimate.sum / estimate.count),
            evidence,
            interval: [
                interval_end(&bets, better, up, 0.0, 1.0),
                interval_end(&bets, better, down, 1.0, 0.0),
            ],
        }
    }
}

/// Each capital is monotone towards its rejected end. Return the nearest accepted mean,
/// including the endpoint when even the most extreme mean is still accepted.
fn interval_end(
    bets: &[(f64, f64)],
    threshold: f64,
    factor: fn(f64, f64, f64) -> f64,
    mut outside: f64,
    mut inside: f64,
) -> f64 {
    let rejected = |mean: f64| {
        bets.iter()
            .map(|&(score, bet)| factor(bet, score, mean))
            .sum::<f64>()
            >= threshold
    };
    if !rejected(outside) {
        return outside;
    }
    for _ in 0..BISECTIONS {
        let middle = outside.midpoint(inside);
        if rejected(middle) {
            outside = middle;
        } else {
            inside = middle;
        }
    }
    inside
}

/// Fixed-sample Hoeffding bounds for independent pairs with outcomes in [0, 1].
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub(super) struct Fixed {
    /// `a`'s win rate: the mean over pairs of the share of the two matches it won.
    pub(super) win_rate: f64,
    /// The win rate's one-sided lower bound at `level`.
    pub(super) lower_bound: f64,
    /// One-sided confidence level after the family's Bonferroni correction.
    pub(super) level: f64,
    /// `a`'s mean pair score, a draw counting half.
    pub(super) score: f64,
    /// Its two-sided interval at level 1 − `alpha`, within [0, 1].
    pub(super) interval: [f64; 2],
}

/// Fixed-sample bounds on pair means, including when every observed pair has the same score.
#[must_use]
pub(super) fn fixed(pairs: &[Pair], alpha: f64, family: u32) -> Option<Fixed> {
    let mut count = 0.0_f64;
    let mut wins = 0.0_f64;
    let mut scores = 0.0_f64;
    for pair in pairs {
        count += 1.0_f64;
        wins += pair.win_share();
        scores += pair.score();
    }
    if count < 2.0_f64 {
        return None;
    }
    let win_rate = wins / count;
    let score = scores / count;
    let family = f64::from(family);
    let radius = |log_tails: f64| ((log_tails - alpha.ln()) / (2.0 * count)).sqrt();
    let half = radius(LN_2);
    Some(Fixed {
        win_rate,
        lower_bound: (win_rate - radius(family.ln())).max(0.0),
        level: 1.0 - alpha / family,
        score,
        interval: [(score - half).max(0.0), (score + half).min(1.0)],
    })
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::default_numeric_fallback,
        reason = "literal score tables and reference values"
    )]

    use super::{Decision, Pair, Sequential, fixed};
    use core::iter::repeat_with;
    use rand::{RngExt as _, SeedableRng as _};
    use rand_chacha::ChaCha8Rng;

    const DEFAULT: Sequential = Sequential {
        delta: 0.05,
        alpha: 0.05,
        beta: 0.05,
    };

    /// The pair scores of the trial of `basic` against `random` on the 2026-12-06 pool,
    /// as counts of 0, 1/4, 1/2, 3/4 and 1.
    const BASIC_RANDOM: [u32; 5] = [27, 0, 229, 1, 243];

    /// A pair of each score, in quarters; a half is a win and a loss.
    const SCORED: [Pair; 5] = [
        Pair { wins: 0, draws: 0 },
        Pair { wins: 0, draws: 1 },
        Pair { wins: 1, draws: 0 },
        Pair { wins: 1, draws: 1 },
        Pair { wins: 2, draws: 0 },
    ];

    fn scores(counts: [u32; 5]) -> Vec<Pair> {
        let mut pairs = Vec::new();
        for (pair, count) in SCORED.into_iter().zip(counts) {
            for _ in 0..count {
                pairs.push(pair);
            }
        }
        pairs
    }

    /// `pairs` pairs drawn from `counts` in proportion.
    fn drawn(counts: [u32; 5], pairs: usize, seed: u64) -> Vec<Pair> {
        let pool = scores(counts);
        let mut random = ChaCha8Rng::seed_from_u64(seed);
        repeat_with(|| pool[random.random_range(0..pool.len())])
            .take(pairs)
            .collect()
    }

    #[test]
    fn two_swept_pairs_do_not_establish_a_population_win_rate_above_half() {
        // A fair opponent that always wins or loses both seats sweeps two pairs one time in four.
        let compared = fixed(&[SCORED[4]; 2], 0.05, 2).unwrap();
        assert!(compared.lower_bound <= 0.5);
        assert!(compared.interval[0] <= 0.5);
        assert_eq!(compared.interval[1], 1.0);
    }

    #[test]
    fn identical_deterministic_strategies_show_no_difference_without_stopping_early() {
        // Two copies of one deterministic strategy split every pair: each wins on the same seat.
        let tested = DEFAULT.run(&[SCORED[2]; 2000]);
        assert_eq!(tested.decision, Some(Decision::NoDifference));
        assert!((20..100).contains(&tested.pairs), "{tested:?}");
        let [low, high] = tested.interval;
        assert!(low < 0.5 && 0.5 < high, "{tested:?}");
    }

    #[test]
    fn a_clearly_better_strategy_is_declared_better_with_an_interval_above_one_half() {
        let tested = DEFAULT.run(&drawn(BASIC_RANDOM, 2000, 1));
        assert_eq!(tested.decision, Some(Decision::ABetter));
        assert!(tested.interval[0] > 0.5, "{tested:?}");
    }

    #[test]
    fn exchanging_the_strategies_mirrors_the_decision_the_evidence_and_the_interval() {
        let pairs = drawn([3, 1, 4, 1, 5], 2000, 2);
        let mirrored: Vec<Pair> = pairs
            .iter()
            .map(|pair| Pair {
                wins: 2_u8.saturating_sub(pair.wins).saturating_sub(pair.draws),
                draws: pair.draws,
            })
            .collect();
        let (tested, exchanged) = (DEFAULT.run(&pairs), DEFAULT.run(&mirrored));
        let flip = |decision| match decision {
            Some(Decision::ABetter) => Some(Decision::BBetter),
            Some(Decision::BBetter) => Some(Decision::ABetter),
            other => other,
        };
        assert_eq!(exchanged.decision, flip(tested.decision));
        assert_eq!(exchanged.pairs, tested.pairs);
        let close = |left: f64, right: f64| (left - right).abs() < 1e-9;
        let [low, high] = tested.interval;
        let [mirror_low, mirror_high] = exchanged.interval;
        assert!(close(mirror_low, 1.0 - high) && close(mirror_high, 1.0 - low));
        for (left, right) in [
            (tested.evidence.a_better, exchanged.evidence.b_better),
            (
                tested.evidence.not_a_better,
                exchanged.evidence.not_b_better,
            ),
        ] {
            assert!(close(left, right), "{tested:?} {exchanged:?}");
        }
    }

    #[test]
    fn scores_that_settle_nothing_before_the_cap_leave_the_test_open() {
        // Within the indifference zone and far too few pairs to tell.
        let tested = DEFAULT.run(&scores([5, 0, 0, 0, 6]));
        assert_eq!((tested.decision, tested.pairs), (None, 11));
    }

    /// The bets keep their promise on whole runs: wrong decisions stay within `alpha` and
    /// `beta` when pairs are drawn from a distribution like the trial's equal strategies.
    #[test]
    fn wrong_decisions_stay_within_the_error_rates() {
        let runs = 400_u32;
        let mut wrong = [0_u32; 2];
        for run in 0..runs {
            // Equal strategies: every decision but no difference is wrong.
            let equal = DEFAULT.run(&drawn([6, 0, 13, 0, 6], 2000, u64::from(run)));
            // `a` better by exactly delta: no difference is wrong.
            let better = DEFAULT.run(&drawn([19, 0, 52, 0, 29], 2000, u64::from(run)));
            if matches!(equal.decision, Some(Decision::ABetter | Decision::BBetter)) {
                wrong[0] += 1;
            }
            if better.decision == Some(Decision::NoDifference) {
                wrong[1] += 1;
            }
        }
        let rates = wrong.map(|count| f64::from(count) / f64::from(runs));
        // Three standard errors of a 5% rate over 400 runs above the promised 5%.
        assert!(rates[0] <= 0.083 && rates[1] <= 0.083, "{rates:?}");
    }

    #[test]
    fn a_baseline_bound_reads_wins_while_the_score_counts_draws_half() {
        let pairs = [SCORED[4], SCORED[4], SCORED[1], SCORED[0]].repeat(25);
        let compared = fixed(&pairs, 0.05, 3).unwrap();
        // Python math references for 100 pairs, three win-rate bounds and one score interval.
        for (value, expected) in [
            (compared.win_rate, 0.5),
            (compared.score, 0.5625),
            (compared.level, 59.0 / 60.0),
            (compared.lower_bound, 0.356_920_571_670_451_16),
            (compared.interval[0], 0.426_689_848_425_938_05),
            (compared.interval[1], 0.698_310_151_574_062),
        ] {
            assert!((value - expected).abs() < 1e-12, "{compared:?}");
        }
        assert!(fixed(&[SCORED[4]], 0.05, 2).is_none());
    }
}
