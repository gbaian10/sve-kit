//! A serial entry point for pinned-core timing and external stack profilers.

use super::note;
use divan::{Bencher, black_box};
use rustix::time::{ClockId, clock_gettime};
use std::env::{VarError, var};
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

// schedstat only advances at scheduler accounting points, too coarse for sub-millisecond edges.
pub(super) fn cpu_ns() -> u64 {
    let time = clock_gettime(ClockId::ThreadCPUTime);
    u64::try_from(time.tv_sec)
        .unwrap()
        .checked_mul(1_000_000_000)
        .and_then(|seconds| seconds.checked_add(u64::try_from(time.tv_nsec).unwrap()))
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
                drop(trace(|| operation(input)));
            }
            Mode::Work => drop(work(name, || operation(input))),
        }
    }
}

pub(super) fn trace<O, F>(operation: F) -> O
where
    F: FnOnce() -> O,
{
    let mut out = stdout().lock();
    out.write_all(b"SVE_ALLOC_START\n").unwrap();
    let output = black_box(operation());
    out.write_all(b"SVE_ALLOC_STOP\n").unwrap();
    output
}

#[cfg(feature = "bench-probes")]
pub(super) fn work<O, F>(name: &str, operation: F) -> O
where
    F: FnOnce() -> O,
{
    let (output, work) = bench_probes::measure(operation);
    note(format!(
        "work {name} game_clones={} writes={} slots={} pages={} live_writes={} live_slots={} live_pages={}",
        work.clones,
        work.all.writes,
        work.all.slots.len(),
        work.all.pages(),
        work.live.writes,
        work.live.slots.len(),
        work.live.pages()
    ));
    black_box(output)
}

#[cfg(not(feature = "bench-probes"))]
#[expect(
    clippy::panic,
    reason = "A work run requires a build with the counters."
)]
pub(super) fn work<O, F>(_name: &str, _operation: F) -> O
where
    F: FnOnce() -> O,
{
    panic!("SVE_BENCH_MODE=work requires --features bench-probes");
}
