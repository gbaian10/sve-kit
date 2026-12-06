//! Strength statistics over pair scores: the paired sequential test that compares two
//! strategies, and the fixed-sample bounds that compare one with a baseline.
//!
//! A pair score is strategy `a`'s mean score over the two matches of a pairing unit. Units
//! are drawn independently, so their scores are independent draws from one distribution on
//! [0, 1]; neither the test nor its interval assumes anything else about that distribution.

#![expect(clippy::float_arithmetic, reason = "statistics on pair scores")]

use serde::{Deserialize, Serialize};

/// The most a bet may stake of the capital on one pair, so that no single pair can more
/// than halve the evidence.
const MAX_STAKE: f64 = 0.5;

/// Bisection steps for an interval end: the end is exact to 2^-60.
const BISECTIONS: usize = 60;

/// Strategy `a`'s results in the two matches of a pairing unit; it lost the others.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pair {
    /// Matches `a` won.
    pub wins: u8,
    /// Matches drawn.
    pub draws: u8,
}

impl Pair {
    /// The pair score in quarters: 0 for two losses up to 4 for two wins.
    #[must_use]
    pub const fn quarters(self) -> u8 {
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
pub struct Sequential {
    /// The smallest difference that matters: `a` is meaningfully better when its expected
    /// pair score is at least 1/2 + `delta`.
    pub delta: f64,
    /// Chance of declaring a better strategy when the two are equal, split between the two
    /// directions; the interval is at level 1 − `alpha`.
    pub alpha: f64,
    /// Chance of declaring no difference when one is better by `delta` or more.
    pub beta: f64,
}

/// What a sequential test decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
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
pub struct Evidence {
    /// Against an expected pair score of at most 1/2.
    pub a_better: f64,
    /// Against at least 1/2.
    pub b_better: f64,
    /// Against at least 1/2 + `delta`.
    pub not_a_better: f64,
    /// Against at most 1/2 − `delta`.
    pub not_b_better: f64,
}

/// A sequential test run over pair scores in pair order.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Tested {
    /// The first decision reached, if any.
    pub decision: Option<Decision>,
    /// Pairs entered: up to and including the one that decided, otherwise all.
    pub pairs: usize,
    /// `a`'s mean pair score over them; `None` before the first pair.
    pub score: Option<f64>,
    /// The evidence after the last pair entered.
    pub evidence: Evidence,
    /// The confidence sequence for `a`'s expected pair score after the last pair entered:
    /// valid at level 1 − `alpha` at whatever pair the test stopped.
    pub interval: [f64; 2],
}

/// The natural logarithms of the capital multiples the decisions take.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Thresholds {
    /// 2 / `alpha`: a better strategy, `alpha` split between the two directions.
    pub better: f64,
    /// 1 / `beta`: no difference.
    pub no_difference: f64,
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

/// Total log capital of the bets on `scores`, each sized by the matching entry of `bets`.
fn capital(scores: &[f64], bets: &[f64], factor: impl Fn(f64, f64) -> f64) -> f64 {
    scores
        .iter()
        .zip(bets)
        .map(|(score, bet)| factor(*bet, *score))
        .sum()
}

impl Sequential {
    /// The decisions' thresholds.
    #[must_use]
    pub fn thresholds(&self) -> Thresholds {
        Thresholds {
            better: (2.0 / self.alpha).ln(),
            no_difference: (1.0 / self.beta).ln(),
        }
    }

    /// Enter `pairs` in order until a decision is reached.
    ///
    /// The bet on each pair is sized from the pairs before it, as the growth-optimal stake
    /// for a shift of `delta` against the variance estimated so far. A better strategy is
    /// declared once a bet against 1/2 multiplies its capital by 2 / `alpha`, no difference
    /// once the bets against 1/2 ± `delta` both reach 1 / `beta`.
    #[must_use]
    pub fn run(&self, pairs: &[Pair]) -> Tested {
        let scores: Vec<f64> = pairs.iter().map(|pair| pair.score()).collect();
        let (lower, upper) = (0.5_f64 - self.delta, 0.5_f64 + self.delta);
        let Thresholds {
            better,
            no_difference: equal,
        } = self.thresholds();
        let mut estimate = Estimate::default();
        let mut evidence = Evidence::default();
        let mut bets = Vec::with_capacity(scores.len());
        let mut decision = None;
        for &score in &scores {
            let bet = self.delta / self.delta.mul_add(self.delta, estimate.variance());
            bets.push(bet);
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
        let entered = scores.get(..bets.len()).unwrap_or(&scores);
        Tested {
            decision,
            pairs: bets.len(),
            score: (estimate.count > 0.0_f64).then(|| estimate.sum / estimate.count),
            evidence,
            interval: [
                lower_end(entered, &bets, better),
                upper_end(entered, &bets, better),
            ],
        }
    }
}

/// The least mean the bets that the score exceeds it have not rejected; their capital only
/// falls as the mean rises, and never exceeds 1 at a mean of 1.
fn lower_end(scores: &[f64], bets: &[f64], threshold: f64) -> f64 {
    let rejected =
        |mean: f64| capital(scores, bets, |bet, score| up(bet, score, mean)) >= threshold;
    if !rejected(0.0_f64) {
        return 0.0_f64;
    }
    let (mut outside, mut inside) = (0.0_f64, 1.0_f64);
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

/// The greatest mean the bets that the score falls short of it have not rejected.
fn upper_end(scores: &[f64], bets: &[f64], threshold: f64) -> f64 {
    let rejected =
        |mean: f64| capital(scores, bets, |bet, score| down(bet, score, mean)) >= threshold;
    if !rejected(1.0_f64) {
        return 1.0_f64;
    }
    let (mut inside, mut outside) = (0.0_f64, 1.0_f64);
    for _ in 0..BISECTIONS {
        let middle = inside.midpoint(outside);
        if rejected(middle) {
            outside = middle;
        } else {
            inside = middle;
        }
    }
    inside
}

/// A strategy against a baseline over a fixed number of pairs, by the normal approximation
/// to the mean of independent pairs.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Fixed {
    /// `a`'s win rate: the mean over pairs of the share of the two matches it won.
    pub win_rate: f64,
    /// The win rate's one-sided lower bound at `level`.
    pub lower_bound: f64,
    /// 1 − `alpha` / family size: Bonferroni's share, so that a family's bounds hold together
    /// with probability 1 − `alpha`.
    pub level: f64,
    /// `a`'s mean pair score, a draw counting half.
    pub score: f64,
    /// Its two-sided interval at level 1 − `alpha`, within [0, 1].
    pub interval: [f64; 2],
}

/// The mean of `values` and its standard error from the sample variance; `None` for fewer
/// than two values.
fn mean_error(values: impl ExactSizeIterator<Item = f64> + Clone) -> Option<(f64, f64)> {
    let count = f64::from(u32::try_from(values.len()).ok()?);
    if count < 2.0_f64 {
        return None;
    }
    let mean = values.clone().sum::<f64>() / count;
    let squares: f64 = values.map(|value| (value - mean).powi(2)).sum();
    Some((mean, (squares / (count - 1.0) / count).sqrt()))
}

/// Compare `a` with a baseline on `pairs`, one of `family` comparisons whose bounds must
/// hold together at level 1 − `alpha`; `None` for fewer than two pairs.
#[must_use]
pub fn fixed(pairs: &[Pair], alpha: f64, family: u32) -> Option<Fixed> {
    let level = 1.0_f64 - alpha / f64::from(family.max(1));
    let (win_rate, win_error) = mean_error(pairs.iter().map(|pair| pair.win_share()))?;
    let (score, score_error) = mean_error(pairs.iter().map(|pair| pair.score()))?;
    let half = normal_quantile(1.0 - alpha / 2.0) * score_error;
    Some(Fixed {
        win_rate,
        lower_bound: normal_quantile(level).mul_add(-win_error, win_rate),
        level,
        score,
        interval: [(score - half).max(0.0), (score + half).min(1.0)],
    })
}

/// The quantile of the standard normal distribution at probability `p` in (0, 1), by
/// Wichura's algorithm AS 241 (PPND16), accurate to about 1e-16.
#[expect(
    clippy::unreadable_literal,
    clippy::excessive_precision,
    reason = "AS 241's published coefficients, digit for digit"
)]
fn normal_quantile(p: f64) -> f64 {
    const CENTRAL: [[f64; 8]; 2] = [
        [
            3.387132872796366608,
            133.14166789178437745,
            1971.5909503065514427,
            13731.693765509461125,
            45921.953931549871457,
            67265.770927008700853,
            33430.575583588128105,
            2509.0809287301226727,
        ],
        [
            1.0,
            42.313330701600911252,
            687.1870074920579083,
            5394.1960214247511077,
            21213.794301586595867,
            39307.89580009271061,
            28729.085735721942674,
            5226.495278852545925,
        ],
    ];
    const NEAR: [[f64; 8]; 2] = [
        [
            1.42343711074968357734,
            4.6303378461565452959,
            5.7694972214606914055,
            3.64784832476320460504,
            1.27045825245236838258,
            0.24178072517745061177,
            0.0227238449892691845833,
            7.7454501427834140764e-4,
        ],
        [
            1.0,
            2.05319162663775882187,
            1.6763848301838038494,
            0.68976733498510000455,
            0.14810397642748007459,
            0.0151986665636164571966,
            5.475938084995344946e-4,
            1.05075007164441684324e-9,
        ],
    ];
    const FAR: [[f64; 8]; 2] = [
        [
            6.6579046435011037772,
            5.4637849111641143699,
            1.7848265399172913358,
            0.29656057182850489123,
            0.026532189526576123093,
            0.0012426609473880784386,
            2.71155556874348757815e-5,
            2.01033439929228813265e-7,
        ],
        [
            1.0,
            0.59983220655588793769,
            0.13692988092273580531,
            0.0148753612908506148525,
            7.868691311456132591e-4,
            1.8463183175100546818e-5,
            1.4215117583164458887e-7,
            2.04426310338993978564e-15,
        ],
    ];
    let ratio = |[numerator, denominator]: &[[f64; 8]; 2], at: f64| {
        let horner = |coefficients: &[f64; 8]| {
            coefficients
                .iter()
                .rev()
                .fold(0.0_f64, |sum, coefficient| sum.mul_add(at, *coefficient))
        };
        horner(numerator) / horner(denominator)
    };
    let q = p - 0.5_f64;
    if q.abs() <= 0.425_f64 {
        return q * ratio(&CENTRAL, q.mul_add(-q, 0.180_625_f64));
    }
    let tail = (-p.min(1.0 - p).ln()).sqrt();
    let quantile = if tail <= 5.0_f64 {
        ratio(&NEAR, tail - 1.6_f64)
    } else {
        ratio(&FAR, tail - 5.0_f64)
    };
    if q < 0.0_f64 { -quantile } else { quantile }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::default_numeric_fallback,
        reason = "literal score tables and reference values"
    )]

    use super::{Decision, Pair, Sequential, fixed, mean_error, normal_quantile};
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
    fn the_normal_quantile_matches_reference_values_in_every_region() {
        // Reference values from an independent AS 241 implementation (Python's NormalDist).
        for (p, expected) in [
            (0.5, 0.0),
            (0.975, 1.959_963_984_540_053_6),
            (0.9875, 2.241_402_727_604_946_4),
            (0.025, -1.959_963_984_540_053_8),
            (0.999_999, 4.753_424_308_817_089),
            (1e-12, -7.034_483_825_301_132),
        ] {
            let quantile = normal_quantile(p);
            assert!(
                (quantile - expected).abs() <= 1e-14 * expected.abs().max(1.0),
                "{p}: {quantile}"
            );
        }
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
        let pairs = [SCORED[4], SCORED[4], SCORED[1], SCORED[0]];
        let compared = fixed(&pairs, 0.05, 2).unwrap();
        // Win shares 1, 1, 0, 0 and scores 1, 1, 1/4, 0; the family of two halves alpha.
        let win_error = (1.0_f64 / 3.0 / 4.0).sqrt();
        for (value, expected) in [
            (compared.win_rate, 0.5),
            (compared.score, 0.5625),
            (compared.level, 0.975),
            (
                compared.lower_bound,
                1.959_963_984_540_053_6_f64.mul_add(-win_error, 0.5),
            ),
        ] {
            assert!((value - expected).abs() < 1e-12, "{compared:?}");
        }
        assert_eq!(mean_error([1.0].into_iter()), None);
    }
}
