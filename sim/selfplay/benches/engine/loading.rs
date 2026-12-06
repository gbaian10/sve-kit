//! Loading the authored effects: the schema, lowering and the whole selection.

use crate::{INPUTS, note};
use divan::Bencher;
use serde_json::Value;
use sve_engine::catalog::CurrentSelectionLoader;
use sve_engine::ir::lowering::ExpandedLowerer;

#[divan::bench]
fn compile_schema(bencher: Bencher<'_, '_>) {
    drop(ExpandedLowerer::new().unwrap());
    let bytes = include_bytes!("../../../../dsl/author-nodes.schema.json").len();
    note(format!("compile_schema: {bytes} schema bytes"));
    bencher.bench(ExpandedLowerer::new);
}

fn accepted_authors() -> impl Iterator<Item = &'static Value> {
    INPUTS.selection["authors"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|author| author["status"] == "accepted")
}

#[divan::bench(sample_count = 10, sample_size = 1)]
fn lower_authors(bencher: Bencher<'_, '_>) {
    let lowerer = ExpandedLowerer::new().unwrap();
    let authors: Vec<_> = accepted_authors().map(|author| &author["input"]).collect();
    assert!(!authors.is_empty(), "no accepted authors to lower");
    let lower = || {
        authors
            .iter()
            .map(|input| lowerer.lower_current(input))
            .collect::<Result<Vec<_>, _>>()
    };
    drop(lower().unwrap());
    note(format!("lower_authors: {} author inputs", authors.len()));
    bencher.bench(lower);
}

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
    let printings = accepted_authors()
        .map(|author| author["printings"].as_array().unwrap().len())
        .sum::<usize>();
    assert!(printings > 0, "no accepted printings to select");
    assert_eq!(
        select(&mut CurrentSelectionLoader::new().unwrap())
            .unwrap()
            .current
            .len(),
        printings,
        "selection must cover every accepted printing"
    );
    note(format!(
        "select_all: {} snapshot records in {} bytes, {printings} printings with a program",
        INPUTS.snapshot.lines().count(),
        INPUTS.snapshot.len()
    ));
    bencher
        .with_inputs(|| CurrentSelectionLoader::new().unwrap())
        .bench_refs(select);
}
