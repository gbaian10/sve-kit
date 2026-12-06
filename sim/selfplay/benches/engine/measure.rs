//! A serial entry point for pinned-core timing and external stack profilers.

use super::note;
use divan::{Bencher, black_box};
use std::env::{VarError, var};
use std::fs::read_to_string;
use std::io::{Write as _, stdout};
use std::time::Instant;
#[cfg(feature = "bench-probes")]
use sve_engine::bench_probes;
use sve_selfplay::baseline::{peak_kib, restart_peak};

pub(super) enum Samples<'bench, 'options> {
    Divan(Bencher<'bench, 'options>),
    Serial {
        name: String,
        mode: Mode,
        runs: usize,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Time,
    Trace,
    Work,
}

impl Mode {
    #[expect(
        clippy::panic,
        reason = "Invalid benchmark settings must stop the run."
    )]
    pub(super) fn from_env() -> Self {
        match var("SVE_BENCH_MODE").as_deref() {
            Ok("trace") => Self::Trace,
            Ok("work") => Self::Work,
            Ok("time") | Err(VarError::NotPresent) => Self::Time,
            mode => panic!("unknown SVE_BENCH_MODE {mode:?}"),
        }
    }
}

fn cpu_ns() -> u64 {
    read_to_string("/proc/thread-self/schedstat")
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap()
}

impl Samples<'_, '_> {
    pub(super) fn run<I, O, P, F>(self, prepare: P, operation: F)
    where
        P: FnMut() -> I,
        F: FnMut(I) -> O,
    {
        match self {
            Self::Divan(bencher) => bencher.with_inputs(prepare).bench_local_values(operation),
            Self::Serial { name, mode, runs } => serial(&name, mode, runs, prepare, operation),
        }
    }
}

fn serial<I, O, P, F>(name: &str, mode: Mode, runs: usize, mut prepare: P, mut operation: F)
where
    P: FnMut() -> I,
    F: FnMut(I) -> O,
{
    for _ in 0..runs {
        let input = black_box(prepare());
        match mode {
            Mode::Time => {
                let peak_reset = restart_peak();
                let cpu = cpu_ns();
                let start = Instant::now();
                let output = black_box(operation(input));
                let wall = start.elapsed().as_nanos();
                let used = cpu_ns().saturating_sub(cpu);
                let peak = peak_kib().unwrap_or_default();
                drop(output);
                note(format!(
                    "sample {name} wall_ns={wall} cpu_ns={used} peak_kib={peak} peak_reset={peak_reset}"
                ));
            }
            Mode::Trace => {
                let mut out = stdout().lock();
                out.write_all(b"SVE_ALLOC_START\n").unwrap();
                let output = black_box(operation(input));
                out.write_all(b"SVE_ALLOC_STOP\n").unwrap();
                drop(output);
            }
            Mode::Work => work(name, || operation(input)),
        }
    }
}

#[cfg(feature = "bench-probes")]
fn work<O, F>(name: &str, operation: F)
where
    F: FnOnce() -> O,
{
    let (output, work) = bench_probes::measure(operation);
    drop(black_box(output));
    note(format!(
        "work {name} game_clones={} writes={} slots={} pages={}",
        work.clones,
        work.writes,
        work.slots.len(),
        work.pages()
    ));
}

#[cfg(not(feature = "bench-probes"))]
#[expect(
    clippy::panic,
    reason = "A work run requires a build with the counters."
)]
fn work<O, F>(_name: &str, _operation: F)
where
    F: FnOnce() -> O,
{
    panic!("SVE_BENCH_MODE=work requires --features bench-probes");
}
