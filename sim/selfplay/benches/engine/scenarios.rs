//! The shared rule scenarios on the typed player entry, one benchmark per kind of question.

use crate::{INPUTS, note};
use alloc::collections::BTreeMap;
use divan::Bencher;
use std::path::Path;
use std::sync::LazyLock;
use sve_engine::adapter::TypedAdapter;
use sve_engine::catalog::{CurrentSelectionLoader, SelectedEffects};
use sve_scenario_runner::{
    AwaitingMode, KnownFailures, Question, RunOptions, gate, load_dir, load_known_failures, run,
};

const OPTIONS: RunOptions = RunOptions {
    require_verified: true,
    awaiting: AwaitingMode::FirstStage,
};

const TESTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests");

fn question_kind(id: &str) -> &str {
    id.split_once('-').map_or(id, |(kind, _)| kind)
}

fn scenario_count(questions: &[Question]) -> usize {
    questions
        .iter()
        .map(|question| question.scenarios.len())
        .sum()
}

static GROUPS: LazyLock<BTreeMap<String, Vec<Question>>> = LazyLock::new(|| {
    let questions = load_dir(&Path::new(TESTS).join("rules-scenarios/questions")).unwrap();
    assert!(!questions.is_empty(), "the shared question bank is empty");
    let mut groups = BTreeMap::<String, Vec<Question>>::new();
    for question in questions {
        let kind = question_kind(&question.id).to_owned();
        groups.entry(kind).or_default().push(question);
    }
    groups
});

static REVIEWED: LazyLock<KnownFailures> = LazyLock::new(|| {
    let known =
        load_known_failures(&Path::new(TESTS).join("engine/typed-known-results.yaml")).unwrap();
    assert_eq!(
        GROUPS
            .values()
            .map(|questions| scenario_count(questions))
            .sum::<usize>(),
        known.expected_scenarios,
        "the question bank differs in size from typed-known-results.yaml"
    );
    // A renamed question would otherwise disappear from every group's known failures.
    for entry in &known.known {
        assert!(
            GROUPS
                .values()
                .flatten()
                .any(|question| question.id == entry.question),
            "typed-known-results.yaml lists missing question {}",
            entry.question
        );
        assert!(
            entry.reason.is_some(),
            "typed-known-results.yaml has no failure reason for {} / {}",
            entry.question,
            entry.scenario
        );
    }
    known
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
    GROUPS.keys().map(String::as_str)
}

#[divan::bench(args = kinds(), sample_count = 10, sample_size = 1)]
fn typed_suite(bencher: Bencher<'_, '_>, kind: &str) {
    let questions = &GROUPS[kind];
    let reviewed = KnownFailures {
        expected_scenarios: scenario_count(questions),
        known: REVIEWED
            .known
            .iter()
            .filter(|entry| question_kind(&entry.question) == kind)
            .cloned()
            .collect(),
    };
    // The first run also prepares the runtime cards shared by later games.
    let reports = run(
        &mut TypedAdapter::new(SELECTED.clone()),
        questions,
        None,
        OPTIONS,
    )
    .unwrap();
    let outcome = gate(&reports, &reviewed);
    assert!(
        outcome.ok(),
        "{kind}: expected {} scenarios, ran {}; {} differences from typed-known-results.yaml",
        reviewed.expected_scenarios,
        reports.len(),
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
