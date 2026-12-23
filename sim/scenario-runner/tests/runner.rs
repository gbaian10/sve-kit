//! Validates the runner against the real question set with fake engines.

#![allow(
    clippy::default_numeric_fallback,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::float_arithmetic,
    clippy::absolute_paths,
    clippy::std_instead_of_alloc,
    reason = "test code: fixtures are literal JSON and a panic is a test failure"
)]

#[path = "support/engines.rs"]
mod support;

use std::path::PathBuf;
use std::sync::OnceLock;

use support::{ALL, Mutant, Oracle};
use sve_scenario_runner::{Question, RunOptions, Verdict, load_dir, run, summary};

#[expect(
    clippy::unwrap_used,
    reason = "The repository question set must load before any scenario can run."
)]
fn questions() -> &'static [Question] {
    static QUESTIONS: OnceLock<Vec<Question>> = OnceLock::new();
    QUESTIONS.get_or_init(|| {
        let dir =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/rules-scenarios/questions");
        load_dir(&dir).unwrap()
    })
}

#[test]
fn oracle_passes_every_scenario() {
    let questions = questions();
    let mut engine = Oracle::new(questions);
    let reports = run(&mut engine, questions, None, RunOptions::default()).unwrap();
    let failed: Vec<_> = reports
        .iter()
        .filter(|r| !matches!(r.verdict, Verdict::Pass))
        .map(|r| format!("{} / {}: {:?}", r.question, r.scenario, r.verdict))
        .collect();
    assert_eq!(reports.len(), 722, "{:?}", summary(&reports));
    assert!(
        failed.is_empty(),
        "{} failed, first: {:#?}",
        failed.len(),
        &failed[..failed.len().min(10)]
    );
}

#[test]
fn every_mutation_is_caught_where_it_applies() {
    let questions = questions();
    for &mutation in ALL {
        let mut applied = false;
        let mut engine = Mutant::new(Oracle::new(questions), mutation);
        let reports = run(&mut engine, questions, None, RunOptions::default()).unwrap();
        let scenarios = questions.iter().flat_map(|q| &q.scenarios);
        for (report, scenario) in reports.iter().zip(scenarios) {
            if !scenario
                .expected
                .iter()
                .any(|e| Mutant::applies(mutation, e))
            {
                continue;
            }
            applied = true;
            assert!(
                matches!(report.verdict, Verdict::Fail { .. }),
                "{mutation:?} not caught in {} / {}",
                report.question,
                report.scenario
            );
        }
        assert!(applied, "{mutation:?} never applied");
    }
}
