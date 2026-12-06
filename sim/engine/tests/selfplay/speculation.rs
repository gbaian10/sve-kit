//! Hypothetical copies and their one-step branches on real cards, at the stops of seeded
//! matches.
//!
//! ```bash
//! python3 .github/ci/rust_tests.py test --locked -p sve-engine --lib speculation::tests
//! ```

use super::{Hypothesis, SpeculationError};
use crate::game::player::{QuestionShape, SubmissionKind};
use crate::game::selfplay::MatchOutcome;
use crate::game::{repository, selfplay};
use crate::policy::{Meter, PolicyFailure, Speculation, Standing};
use alloc::collections::BTreeMap;
use core::ops::ControlFlow;
use rand::SeedableRng as _;
use rand_chacha::ChaCha8Rng;

/// Stops of one kind supposed in a match, and answers stepped at each.
const OCCURRENCES: usize = 2;
const ANSWERS: usize = 4;
/// Submissions after which a match has shown enough kinds of stop.
const STEPS: usize = 120;

/// The outer two variant names of a question: its channel and what it asks.
fn kind(shape: &QuestionShape) -> String {
    let text = format!("{shape:?}");
    let names: Vec<&str> = text
        .split(|letter: char| !letter.is_alphanumeric())
        .filter(|name| !name.is_empty())
        .take(2)
        .collect();
    names.join("/")
}

#[derive(Debug, Default)]
struct Seen {
    kinds: BTreeMap<String, usize>,
    /// Stops whose question chooses among hidden cards, which have no copy.
    hidden: usize,
    /// Copies in which the seat would be asked something else.
    diverged: usize,
    /// Stops the default policy lists no answers for.
    unlisted: usize,
    stepped: usize,
    settled: usize,
}

/// A copy shows its seat the board and the question the real game does, and the rules take
/// every answer listed for it: none is refused and none faults.
#[test]
fn stops_of_real_matches_are_supposed_and_every_listed_answer_steps() {
    let selected = repository::selection();
    let pools = selfplay::pools(selected, false);
    assert!(!pools.is_empty(), "no legal construction pool");
    let reports = selfplay::run_seeds(&[11_u64, 12, 13].into_iter(), |seed| {
        let assumed = selfplay::decks(&pools, &mut ChaCha8Rng::seed_from_u64(seed));
        // Decks that need Trigger icons the current facts lack open no match either.
        let hypothesis = Hypothesis::new(selected, &assumed).ok()?;
        let mut seen = Seen::default();
        let outcome = selfplay::run_match(selected, &pools, seed, |game, question, step| {
            if step >= STEPS {
                return Ok(ControlFlow::Break(()));
            }
            let kind = kind(&question.shape);
            let occurrences = seen.kinds.entry(kind.clone()).or_default();
            if *occurrences >= OCCURRENCES {
                return Ok(ControlFlow::Continue(()));
            }
            *occurrences = occurrences.saturating_add(1);
            let viewer = question.actor;
            let copy = match game.hypothetical(viewer, &hypothesis, seed) {
                Ok(copy) => copy,
                Err(SpeculationError::HiddenChoice) => {
                    seen.hidden = seen.hidden.saturating_add(1);
                    return Ok(ControlFlow::Continue(()));
                }
                // The hypothesis is the two real lists: it lacks nothing.
                Err(refusal) => return Err(("hypothetical", format!("{kind}: {refusal:?}"))),
            };
            if copy.observe(viewer).ok() != game.observe(viewer).ok() {
                return Err((
                    "hypothetical",
                    format!("{kind}: the copy shows another board"),
                ));
            }
            let root = Speculation::new(copy, viewer);
            let asked = Standing::Asked {
                actor: viewer,
                question: question.shape.clone(),
            };
            if root.standing() != asked {
                seen.diverged = seen.diverged.saturating_add(1);
                return Ok(ControlFlow::Continue(()));
            }
            let listed = match root.candidates(ANSWERS) {
                Ok(listed) => listed,
                Err(PolicyFailure::InvalidQuestion) => {
                    return Err(("candidates", format!("{kind}: not a question")));
                }
                Err(PolicyFailure::NoSolution | PolicyFailure::SearchExhausted) => {
                    seen.unlisted = seen.unlisted.saturating_add(1);
                    return Ok(ControlFlow::Continue(()));
                }
            };
            let mut meter = Meter::new(400);
            for (index, choice) in listed.choices.iter().enumerate() {
                let Some(taken) = root.step(choice, &mut meter) else {
                    return Err(("step", format!("{kind}: answer {index} was not taken")));
                };
                if matches!(
                    taken.kind,
                    SubmissionKind::Rejected | SubmissionKind::EngineFault
                ) {
                    let detail = format!("{kind}: answer {index} was {:?}", taken.kind);
                    return Err(("step", detail));
                }
                seen.stepped = seen.stepped.saturating_add(1);
                seen.settled = seen.settled.saturating_add(usize::from(taken.settled));
            }
            Ok(ControlFlow::Continue(()))
        });
        Some((outcome, seen))
    });
    let mut kinds = BTreeMap::<String, usize>::new();
    let (mut stepped, mut settled, mut matches) = (0_usize, 0_usize, 0_usize);
    for (seed, report) in reports {
        let Some((outcome, seen)) = report else {
            continue;
        };
        if let MatchOutcome::Failed(failure) = outcome {
            panic!("seed {seed}: {failure}");
        }
        matches += 1;
        stepped += seen.stepped;
        settled += seen.settled;
        for (kind, occurrences) in seen.kinds {
            *kinds.entry(kind).or_default() += occurrences;
        }
    }
    assert!(matches > 1, "{matches} matches opened");
    assert!(kinds.len() > 8, "{kinds:?}");
    // Nearly every step reaches a main action or the end within its budget.
    assert!(
        stepped > 40 && settled * 10 > stepped * 9,
        "{settled} of {stepped}"
    );
}
