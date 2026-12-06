//! Engine speed on the generated public inputs: fixed whole matches, the typed scenario suite
//! and loading the authored effects.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "Missing or malformed inputs and a failed check must stop the benchmarks."
)]

extern crate alloc;

#[path = "../../../battle-host/tests/support/fixture.rs"]
mod fixture;
mod loading;
mod matches;
mod measure;
#[path = "../../tests/support/public_cards.rs"]
mod public_cards;
#[path = "../../../engine/tests/support/rule_fixtures.rs"]
mod rule_fixtures;
#[cfg(feature = "bench-steps")]
mod sampled;
mod scenarios;
mod speculation;

use measure::{Mode, Samples};
use public_cards::Inputs;
use std::env::{var, var_os};
use std::io::{Write as _, stdout};
use std::path::Path;
use std::sync::{LazyLock, Mutex};

static INPUTS: LazyLock<Inputs> = LazyLock::new(public_cards::inputs);

// Writing during a benchmark would interrupt Divan's timing table.
static NOTES: Mutex<Vec<String>> = Mutex::new(Vec::new());

#[cfg(feature = "bench-alloc")]
#[global_allocator]
static ALLOC: divan::AllocProfiler = divan::AllocProfiler::system();

fn note(line: String) {
    NOTES.lock().unwrap().push(line);
}

fn main() {
    run();
    let mut output = stdout().lock();
    for line in NOTES.lock().unwrap().iter() {
        drop(writeln!(output, "{line}"));
    }
}

fn run() {
    #[cfg(feature = "bench-steps")]
    if let Ok(action) = var("SVE_BENCH_SAMPLED") {
        sampled::run(&action);
        return;
    }
    if let Some(folder) = var_os("SVE_BENCH_EVIDENCE") {
        matches::verify(Path::new(&folder));
    } else if let Ok(selection) = var("SVE_BENCH_CASE") {
        let (operation, case) = selection.split_once(':').unwrap();
        let samples = Samples::Serial {
            name: selection.clone(),
            mode: Mode::from_env(),
            runs: var("SVE_BENCH_RUNS").map_or(1, |value| value.parse().unwrap()),
        };
        if operation == "full_match" {
            matches::measure(case, samples);
        } else {
            speculation::measure(operation, case, samples);
        }
    } else {
        divan::main();
    }
}
