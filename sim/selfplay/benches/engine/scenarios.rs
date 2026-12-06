//! The shared rule scenarios on the typed player entry, one benchmark per kind of question.

use crate::{INPUTS, note};
use alloc::collections::BTreeMap;
use divan::Bencher;
use std::path::PathBuf;
use std::sync::LazyLock;
use sve_engine::adapter::TypedAdapter;
use sve_engine::catalog::{CurrentSelectionLoader, SelectedEffects};
use sve_scenario_runner::{
    AwaitingMode, KnownFailures, Question, RunOptions, gate, load_dir, load_known_failures, run,
};

/// How the typed exam runs the suite.
const OPTIONS: RunOptions = RunOptions {
    require_verified: true,
    awaiting: AwaitingMode::FirstStage,
};

/// The question bank by the kind each identifier begins with, and the reviewed results.
struct Bank {
    kinds: BTreeMap<String, Vec<Question>>,
    scenarios: usize,
    known: KnownFailures,
}

static BANK: LazyLock<Bank> = LazyLock::new(|| {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let questions = load_dir(&root.join("tests/rules-scenarios/questions")).unwrap();
    let known = load_known_failures(&root.join("tests/engine/typed-known-results.yaml")).unwrap();
    let scenarios = questions
        .iter()
        .map(|question| question.scenarios.len())
        .fold(0_usize, usize::saturating_add);
    let mut kinds = BTreeMap::<String, Vec<Question>>::new();
    for question in questions {
        let kind = question.id.split('-').next().unwrap_or_default().to_owned();
        kinds.entry(kind).or_default().push(question);
    }
    Bank {
        kinds,
        scenarios,
        known,
    }
});

/// Every effect of the selection, loaded once and shared by all adapters.
static SELECTED: LazyLock<SelectedEffects> = LazyLock::new(|| {
    CurrentSelectionLoader::new()
        .unwrap()
        .select_with_rules(
            &INPUTS.snapshot,
            &INPUTS.keywords,
            &INPUTS.selection,
            &INPUTS.rules,
            &INPUTS.identity,
        )
        .unwrap()
});

fn kinds() -> impl Iterator<Item = &'static str> {
    BANK.kinds.keys().map(String::as_str)
}

/// Every scenario of one kind of question: fixtures expanded, loaded, decided and compared.
#[divan::bench(args = kinds(), sample_count = 10, sample_size = 1)]
fn typed_suite(bencher: Bencher<'_, '_>, kind: &str) {
    let questions = &BANK.kinds[kind];
    // Not timed: the bank is the reviewed one and this kind's verdicts are the reviewed ones.
    // This first run also prepares the selection's runtime cards, which every later game shares.
    assert!(
        BANK.scenarios == BANK.known.expected_scenarios,
        "the bank has {} scenarios and the reviewed results expect {}",
        BANK.scenarios,
        BANK.known.expected_scenarios
    );
    let reports = run(
        &mut TypedAdapter::new(SELECTED.clone()),
        questions,
        None,
        OPTIONS,
    )
    .unwrap();
    let reviewed = KnownFailures {
        // The count is reviewed for the whole bank, not for a kind.
        expected_scenarios: reports.len(),
        known: BANK
            .known
            .known
            .iter()
            .filter(|entry| {
                questions
                    .iter()
                    .any(|question| question.id == entry.question)
            })
            .cloned()
            .collect(),
    };
    let outcome = gate(&reports, &reviewed);
    assert!(
        outcome.ok(),
        "{kind}: {} verdicts differ from tests/engine/typed-known-results.yaml",
        outcome.problems.len()
    );
    note(format!(
        "typed_suite {kind}: {} questions, {} scenarios ({} pass, {} listed)",
        questions.len(),
        reports.len(),
        outcome.passed,
        outcome.known
    ));
    bencher
        .with_inputs(|| TypedAdapter::new(SELECTED.clone()))
        .bench_refs(|adapter| run(adapter, questions, None, OPTIONS));
}
