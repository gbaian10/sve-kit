//! Invalid payloads preserve a question; accepted answers commit the entire execution.

use super::allocation::answer as shares;
use super::ordering::{look, looked, order};
use super::search::{cardinality, conditional, hand, search};
use super::*;
use sve_engine::game::internal::{DecisionView, InputDomain, SearchAnswer};
use sve_engine::game::player::Viewer;

pub(super) fn assert_restored(actual: &Game, expected: &Game) {
    assert_rollback(actual, expected, None);
}

fn normalize_memories(debug: &str) -> String {
    let mut remaining = debug;
    let mut normalized = String::new();
    // Only current seat knowledge may differ; catalogue faces and saved origins must still match.
    for _ in 0..2 {
        let (before, knowledge) = remaining.split_once("Knowledge { seen: ").unwrap();
        let (seen, after) = knowledge.split_once(", faces: ").unwrap();
        let (_, rest) = after.split_once(", located: ").unwrap();
        normalized.push_str(before);
        normalized.push_str("Knowledge { seen: ");
        normalized.push_str(seen);
        normalized.push_str(", faces: {}, located: ");
        remaining = rest;
    }
    normalized.push_str(remaining);
    normalized
}

pub(super) fn normalize_saved_memories(actual: &mut Value, expected: &mut Value) {
    for seat in ["P1", "P2"] {
        actual["state"]["knowledge"][seat]["faces"] = Value::Null;
        expected["state"]["knowledge"][seat]["faces"] = Value::Null;
    }
}

pub(super) fn assert_observations_restored(actual: &Game, origin: &Game, published: &Game) {
    for viewer in [Viewer::P1, Viewer::P2] {
        let mut expected = origin.observe(viewer).unwrap();
        for face in published.observe(viewer).unwrap().remembered {
            if !expected.remembered.contains(&face) {
                expected.remembered.push(face);
            }
        }
        expected.remembered.sort_by(|left, right| {
            (&left.card, left.face, left.owner).cmp(&(&right.card, right.face, right.owner))
        });
        assert_eq!(
            actual.observe(viewer).unwrap(),
            expected,
            "rollback retains exactly the previously published memories, with origin locations"
        );
    }
}

pub(super) fn normalize_issuance(debug: &str) -> (String, Vec<u64>) {
    let mut normalized = debug.to_owned();
    let ranges = debug
        .match_indices(", issued: ")
        .take(2)
        .map(|(offset, marker)| {
            let start = offset.checked_add(marker.len()).unwrap();
            let digits = debug
                .get(start..)
                .unwrap()
                .bytes()
                .take_while(u8::is_ascii_digit)
                .count();
            assert!(
                digits > 0,
                "authority debug must include its issuance counter"
            );
            start..start.checked_add(digits).unwrap()
        })
        .collect::<Vec<_>>();
    assert_eq!(ranges.len(), 2, "both seats must carry an issuance counter");
    let issued = ranges
        .iter()
        .map(|range| debug.get(range.clone()).unwrap().parse().unwrap())
        .collect();
    for range in ranges.into_iter().rev() {
        normalized.replace_range(range, "0");
    }
    (normalized, issued)
}

pub(super) fn normalize_saved_issuance(actual: &mut Value, expected: &mut Value) {
    for seat in ["P1", "P2"] {
        let issued = &mut actual["state"]["knowledge"][seat]["issued"];
        let previous = &mut expected["state"]["knowledge"][seat]["issued"];
        assert!(
            issued.as_u64().unwrap() >= previous.as_u64().unwrap(),
            "published handle issuance must never rewind"
        );
        *issued = Value::Null;
        *previous = Value::Null;
    }
}

fn assert_rollback(actual: &Game, expected: &Game, published: Option<&Game>) {
    let mut actual_debug = exact_authority(actual);
    let mut expected_debug = exact_authority(expected);
    if let Some(published) = published {
        assert_observations_restored(actual, expected, published);
        let (normalized_actual, issued) = normalize_issuance(&actual_debug);
        let (normalized_expected, previous) = normalize_issuance(&expected_debug);
        assert!(
            issued
                .iter()
                .zip(&previous)
                .all(|(after, before)| after >= before),
            "published handle issuance must never rewind"
        );
        actual_debug = normalize_memories(&normalized_actual);
        expected_debug = normalize_memories(&normalized_expected);
    }
    let epoch = |debug: &str| -> u64 {
        debug
            .split_once("ir_epoch: ")
            .unwrap()
            .1
            .split(',')
            .next()
            .unwrap()
            .parse()
            .unwrap()
    };
    let actual_epoch = epoch(&actual_debug);
    let expected_epoch = epoch(&expected_debug);
    assert!(
        actual_epoch >= expected_epoch,
        "rollback must retain the epoch high water mark"
    );
    assert_eq!(
        actual_debug,
        expected_debug.replacen(
            &format!("ir_epoch: {expected_epoch},"),
            &format!("ir_epoch: {actual_epoch},"),
            1
        ),
        "rollback must restore authority except verified publication memory and epoch high water marks",
    );
    match serde_json::to_value(expected) {
        Ok(mut before) => {
            let mut after = serde_json::to_value(actual).unwrap();
            after["state"]["ir_epoch"] = before["state"]["ir_epoch"].clone();
            if published.is_some() {
                normalize_saved_issuance(&mut after, &mut before);
                normalize_saved_memories(&mut after, &mut before);
            }
            assert_eq!(after, before, "saved RNG and authority must match");
        }
        Err(_) => {
            assert!(
                serde_json::to_value(actual).is_err(),
                "both sides must reject saves; RNG state is unavailable for this comparison"
            );
        }
    }
    for view in [View::P1, View::P2, View::Referee] {
        assert_eq!(
            actual.projection(view).unwrap(),
            expected.projection(view).unwrap(),
            "all player observations must match",
        );
    }
}

pub(super) fn assert_reverted(actual: &Game, origin: &Game) {
    assert_rollback(actual, origin, Some(origin));
}

pub(super) fn assert_reverted_from(actual: &Game, origin: &Game, published: &Game) {
    assert_rollback(actual, origin, Some(published));
    let origin_issued = normalize_issuance(&exact_authority(origin)).1;
    let published_issued = normalize_issuance(&exact_authority(published)).1;
    let expected = origin_issued
        .iter()
        .zip(published_issued)
        .map(|(before, visible)| (*before).max(visible))
        .collect::<Vec<_>>();
    assert_eq!(
        normalize_issuance(&exact_authority(actual)).1,
        expected,
        "uninterrupted identities must retain exactly the published issuance high water mark"
    );
}

#[expect(
    clippy::panic,
    reason = "Unexpected fixture domains must fail the test."
)]
fn response(question: &DecisionView) -> Answer {
    match &question.domain {
        InputDomain::DeclareName(_) => panic!("unexpected card name declaration"),
        InputDomain::BeforeDraw => Answer::Stepwise(StepwiseAnswer::Continue),
        InputDomain::Distribution(_) => shares(&[(0, 3), (1, 1)]),
        InputDomain::Order(cards) => {
            Answer::Order(cards.iter().rev().map(|card| card.handle).collect())
        }
        InputDomain::Search(_) => Answer::Search(SearchAnswer::Ungrouped(vec![0, 1])),
        InputDomain::SearchPartition(domain) => {
            Answer::SearchPartition(vec![domain.cards[0].handle])
        }
        InputDomain::TokenCapacity { .. }
        | InputDomain::Abilities(_)
        | InputDomain::ResourceEntryPayment { .. }
        | InputDomain::DriveTrigger { .. }
        | InputDomain::WardEntry { .. }
        | InputDomain::DiceReroll { .. }
        | InputDomain::Integer(_)
        | InputDomain::SearchReplacement
        | InputDomain::Targets(_)
        | InputDomain::Pending(_)
        | InputDomain::DamageReplacements(_)
        | InputDomain::TriggerQuota(_)
        | InputDomain::Modes { .. }
        | InputDomain::Quick { .. }
        | InputDomain::OptionalCost
        | InputDomain::CostMaterials(_) => {
            panic!("unexpected transaction fixture question")
        }
    }
}

#[expect(clippy::panic, reason = "Unknown fixture indices must fail the test.")]
fn interactive(kind: usize) -> Vec<Located<Node>> {
    match kind {
        0 => vec![search(conditional(), cardinality(2, 2), hand())],
        1 => vec![search::partition::partition(
            cardinality(1, 1),
            cardinality(1, 1),
        )],
        2 => vec![look(10, 3), order(11, looked(10), Position::Bottom {})],
        3 => vec![up_to(12, 2)],
        _ => panic!("unknown fixture"),
    }
}

#[test]
fn draw_mutation_and_next_question_failures_restore_the_origin() {
    for seat in [1, 2] {
        for next_question in [false, true] {
            let original = game(seat, 3);
            let mut saved = serde_json::to_value(&original).unwrap();
            if next_question {
                saved["state"]["ir_epoch"] = json!(u64::MAX - 3);
            } else {
                saved["state"]["objects"]["d0"]["generation"] = json!(u64::MAX);
            }
            let mut game: Game = serde_json::from_value(saved).unwrap();
            let origin = game.clone();
            game.execute_internal(
                &checked(vec![up_to(1, 2)]),
                &source("synthetic"),
                context(seat),
            )
            .unwrap();
            let question = game.internal_decision(View::Referee).unwrap();
            let error = game
                .answer_internal(question.actor, question.token, response(&question))
                .unwrap_err();
            assert!(
                error.to_string().contains(if next_question {
                    "epoch exhausted"
                } else {
                    "generation"
                }),
                "{error}"
            );
            assert_reverted(&game, &origin);
        }
    }
}

#[test]
fn search_and_partition_mutation_errors_revoke_the_execution() {
    for seat in [1, 2] {
        for partition in [false, true] {
            let original = game(seat, 3);
            let mut saved = serde_json::to_value(&original).unwrap();
            saved["state"]["objects"]["d0"]["generation"] = json!(u64::MAX);
            let mut game: Game = serde_json::from_value(saved).unwrap();
            let origin = game.clone();
            let program = checked(interactive(usize::from(partition)));
            game.execute_internal(&program, &source("synthetic"), context(seat))
                .unwrap();
            let question = game.internal_decision(View::Referee).unwrap();
            let answer = response(&question);
            let mut published = game.clone();
            let result = game.answer_internal(question.actor, question.token, answer);
            let error = if partition {
                result.unwrap();
                let question = game.internal_decision(View::Referee).unwrap();
                published = game.clone();
                game.answer_internal(question.actor, question.token, response(&question))
                    .unwrap_err()
            } else {
                result.unwrap_err()
            };
            assert!(error.to_string().contains("generation"), "{error}");
            assert_reverted_from(&game, &origin, &published);
        }
    }
}

#[test]
fn search_order_and_partition_next_question_errors_are_commit_failures() {
    for seat in [1, 2] {
        for kind in 0..3 {
            let original = game(seat, 5);
            let mut saved = serde_json::to_value(&original).unwrap();
            saved["state"]["ir_epoch"] = json!(
                u64::MAX
                    - match kind {
                        0 | 1 => 4,
                        _ => 5,
                    }
            );
            let mut game: Game = serde_json::from_value(saved).unwrap();
            let origin = game.clone();
            let mut steps = interactive(kind);
            steps.push(up_to(90, 1));
            game.execute_internal(&checked(steps), &source("synthetic"), context(seat))
                .unwrap();
            let published = loop {
                let question = game.internal_decision(View::Referee).unwrap();
                let published = game.clone();
                match game.answer_internal(question.actor, question.token, response(&question)) {
                    Ok(progress) => assert!(!progress.complete),
                    Err(error) => {
                        assert!(error.to_string().contains("epoch exhausted"), "{error}");
                        break published;
                    }
                }
            };
            assert_reverted_from(&game, &origin, &published);
        }
    }
}
