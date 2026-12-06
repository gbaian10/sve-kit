//! Loading the authored effects: the schema, lowering and the whole selection.

use crate::{INPUTS, note};
use divan::Bencher;
use serde_json::Value;
use sve_engine::catalog::CurrentSelectionLoader;
use sve_engine::ir::lowering::ExpandedLowerer;

/// Compiling the bundled expanded schema into a lowerer.
#[divan::bench]
fn compile_schema(bencher: Bencher<'_, '_>) {
    // Not timed: the schema compiles.
    drop(ExpandedLowerer::new().unwrap());
    bencher.bench(ExpandedLowerer::new);
}

/// Validating and lowering every accepted author input with a prepared lowerer.
#[divan::bench(sample_count = 10, sample_size = 1)]
fn lower_authors(bencher: Bencher<'_, '_>) {
    let lowerer = ExpandedLowerer::new().unwrap();
    let authors: Vec<&Value> = INPUTS
        .selection
        .get("authors")
        .and_then(Value::as_array)
        .unwrap()
        .iter()
        .filter_map(|author| author.get("input"))
        .collect();
    let lower = || {
        authors
            .iter()
            .map(|input| lowerer.lower_current(input))
            .collect::<Result<Vec<_>, _>>()
    };
    // Not timed: every input lowers.
    let programs = lower().unwrap();
    note(format!("lower_authors: {} author inputs", programs.len()));
    bencher.bench(lower);
}

/// The whole selection through a new loader: snapshot records, author registration, rule
/// bindings, lowering and candidate admission.
#[divan::bench(sample_count = 10, sample_size = 1)]
fn select_all(bencher: Bencher<'_, '_>) {
    let select = |loader: &mut CurrentSelectionLoader| {
        loader.select_with_rules(
            &INPUTS.snapshot,
            &INPUTS.keywords,
            &INPUTS.selection,
            &INPUTS.rules,
            &INPUTS.identity,
        )
    };
    // Not timed: the selection is accepted.
    let selected = select(&mut CurrentSelectionLoader::new().unwrap()).unwrap();
    note(format!(
        "select_all: {} snapshot records in {} bytes, {} printings with a program",
        INPUTS.snapshot.lines().count(),
        INPUTS.snapshot.len(),
        selected.current.len()
    ));
    bencher
        .with_inputs(|| CurrentSelectionLoader::new().unwrap())
        .bench_refs(select);
}
