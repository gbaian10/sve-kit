use super::super::measure::{Mode, cpu_ns, trace, work};
use super::{Fixture, Set, Site, advanced, decks, prefixes, walk};
use alloc::collections::{BTreeMap, VecDeque};
use core::iter::repeat_with;
use divan::black_box;
use rand::{RngExt as _, SeedableRng as _};
use rand_chacha::ChaCha8Rng;
use std::env::var_os;
use std::fs::read_to_string;
use std::io::{Write as _, stdout};

const RESAMPLES: usize = 2_000;
const BOOTSTRAP_SEED: u64 = 2_835;

const fn quantile(sorted: &[u64], per_mille: usize) -> u64 {
    sorted[sorted
        .len()
        .saturating_mul(per_mille)
        .div_ceil(1_000)
        .saturating_sub(1)]
}

fn intervals(values: &[u64]) -> [[u64; 2]; 2] {
    let mut rng = ChaCha8Rng::seed_from_u64(BOOTSTRAP_SEED);
    let mut resampled = Vec::with_capacity(values.len());
    let mut medians = Vec::with_capacity(RESAMPLES);
    let mut p95s = Vec::with_capacity(RESAMPLES);
    for _ in 0..RESAMPLES {
        resampled
            .extend(repeat_with(|| values[rng.random_range(0..values.len())]).take(values.len()));
        resampled.sort_unstable();
        medians.push(quantile(&resampled, 500));
        p95s.push(quantile(&resampled, 950));
        resampled.clear();
    }
    [medians, p95s].map(|mut distribution| {
        distribution.sort_unstable();
        [quantile(&distribution, 25), quantile(&distribution, 975)]
    })
}

pub(super) struct Counts {
    pub(super) allocations: u64,
    pub(super) reallocations: u64,
}

pub(super) fn counts() -> Vec<Counts> {
    let logfile = var_os("SVE_ALLOC_LOG").unwrap();
    read_to_string(logfile)
        .unwrap()
        .lines()
        .filter_map(|line| line.strip_prefix("total "))
        .map(|line| {
            let fields: BTreeMap<_, _> = line
                .split_whitespace()
                .map(|field| field.split_once('=').unwrap())
                .collect();
            let count = |name| fields[name].parse::<u64>().unwrap();
            Counts {
                allocations: count("malloc")
                    .saturating_add(count("calloc"))
                    .saturating_add(count("aligned")),
                reallocations: count("realloc"),
            }
        })
        .collect()
}

pub(super) fn summary(
    tag: &str,
    metric: &str,
    mut values: Vec<u64>,
    bootstrap: bool,
    total: Option<u64>,
) {
    values.sort_unstable();
    let [p50, p90, p95, p99] = [500, 900, 950, 990].map(|p| quantile(&values, p));
    let mut out = stdout().lock();
    write!(
        out,
        "  {tag:>24} n={:<5} {metric} p50={p50} p95={p95} p90={p90} p99={p99}",
        values.len()
    )
    .unwrap();
    if let Some(total) = total {
        write!(out, " sum={total}").unwrap();
    }
    if bootstrap {
        let [[p50_low, p50_high], [p95_low, p95_high]] = intervals(&values);
        write!(
            out,
            " p50_ci95=[{p50_low},{p50_high}] p95_ci95=[{p95_low},{p95_high}]"
        )
        .unwrap();
    }
    writeln!(out).unwrap();
}

fn summarize(fixture: &Fixture, metric: &str, values: Vec<u64>, bootstrap: bool) {
    assert_eq!(fixture.steps.len(), values.len(), "missing samples");
    let mut by_kind = BTreeMap::<_, Vec<_>>::new();
    let mut by_shape = BTreeMap::<_, Vec<_>>::new();
    for ((_, kind, shape), &value) in fixture.steps.iter().zip(&values) {
        by_kind.entry(kind.name()).or_default().push(value);
        by_shape.entry(shape.as_str()).or_default().push(value);
    }
    summary("all", metric, values, bootstrap, None);
    for (tag, group) in by_kind {
        summary(tag, metric, group, bootstrap, None);
    }
    for (tag, group) in by_shape {
        summary(tag, metric, group, false, None);
    }
}

pub(super) fn medians(runs: &[Vec<u64>], steps: usize) -> Vec<u64> {
    let mut medians = Vec::with_capacity(steps);
    let mut column = Vec::with_capacity(runs.len());
    for index in 0..steps {
        column.extend(runs.iter().map(|run| run[index]));
        column.sort_unstable();
        let low = column[column.len().div_ceil(2).saturating_sub(1)];
        let high = column[column.len().midpoint(0)];
        medians.push(low.midpoint(high));
        column.clear();
    }
    medians
}

pub(super) fn run(
    set: Set,
    pool: &[decks::PooledDeck],
    fixture: &Fixture,
    mode: Mode,
    runs: usize,
) {
    assert!(runs > 0, "sample runs must be positive");
    writeln!(
        stdout().lock(),
        "sampled {} steps={} runs={runs} proof={}",
        set.name(),
        fixture.steps.len(),
        fixture.header.proof
    )
    .unwrap();
    let mut times = Vec::new();
    let matches = prefixes(
        &fixture.header.games,
        fixture.steps.iter().map(|(site, _, _)| *site),
    );
    for _ in 0..runs {
        let requested: VecDeque<Site> = fixture.steps.iter().map(|(site, _, _)| *site).collect();
        let (pending, measured) = walk(
            set,
            matches.iter().copied(),
            pool,
            (requested, Vec::new()),
            move |(pending, measured), site, branch, _, advance| {
                if pending.front() != Some(&site) {
                    return advance(branch);
                }
                pending.pop_front().unwrap();
                let result = match mode {
                    Mode::Time => {
                        let start = cpu_ns();
                        let result = black_box(advance(branch));
                        let elapsed = cpu_ns().saturating_sub(start);
                        measured.push(elapsed);
                        result
                    }
                    Mode::Trace => trace(|| advance(branch)),
                    Mode::Work => {
                        let (game, submit, edge) = site;
                        work(&format!("{}:{game}:{submit}:{edge}", set.name()), || {
                            advance(branch)
                        })
                    }
                };
                assert!(advanced(result), "sample {site:?} did not advance");
                result
            },
        );
        assert!(pending.is_empty(), "some sampled sites were not replayed");
        times.push(measured);
    }
    match mode {
        Mode::Time => summarize(
            fixture,
            "cpu_ns",
            medians(&times, fixture.steps.len()),
            true,
        ),
        Mode::Trace => {
            let allocations = counts();
            assert_eq!(
                fixture.steps.len().saturating_mul(runs),
                allocations.len(),
                "allocation trace and sample counts differ"
            );
            let metric = |read: fn(&Counts) -> u64| -> Vec<Vec<u64>> {
                allocations
                    .chunks_exact(fixture.steps.len())
                    .map(|run| run.iter().map(read).collect())
                    .collect()
            };
            summarize(
                fixture,
                "allocs",
                medians(&metric(|count| count.allocations), fixture.steps.len()),
                false,
            );
            summarize(
                fixture,
                "reallocs",
                medians(&metric(|count| count.reallocations), fixture.steps.len()),
                false,
            );
        }
        Mode::Work => {}
    }
}
