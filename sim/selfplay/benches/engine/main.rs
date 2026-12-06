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
#[path = "../../tests/support/public_cards.rs"]
mod public_cards;
#[path = "../../../engine/tests/support/rule_fixtures.rs"]
mod rule_fixtures;
mod scenarios;

use public_cards::Inputs;
use std::io::{Write as _, stdout};
use std::sync::{LazyLock, Mutex};

static INPUTS: LazyLock<Inputs> = LazyLock::new(public_cards::inputs);

// Writing during a benchmark would interrupt Divan's timing table.
static NOTES: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn note(line: String) {
    NOTES.lock().unwrap().push(line);
}

fn main() {
    divan::main();
    let mut output = stdout().lock();
    for line in NOTES.lock().unwrap().iter() {
        drop(writeln!(output, "{line}"));
    }
}
