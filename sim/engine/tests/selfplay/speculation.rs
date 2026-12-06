//! Hypothetical copies and their one-step branches on real cards, at the stops of seeded
//! matches.
//!
//! ```bash
//! python3 .github/ci/rust_tests.py test --locked -p sve-engine --lib speculation::tests
//! ```

use super::{Hypothesis, SpeculationError};
use crate::game::player::{DecisionShape, QuestionPurpose, QuestionShape, SubmissionKind};
use crate::game::selfplay::MatchOutcome;
use crate::game::{repository, selfplay};
use crate::policy::{Meter, Standing, Stop};
use alloc::collections::BTreeSet;
use core::ops::ControlFlow;
use rand::SeedableRng as _;
use rand_chacha::ChaCha8Rng;
use sve_battle_contract::QuestionId;

/// Candidate answers checked at each distinct kind of question.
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

const fn chooses_hidden_cards(shape: &QuestionShape) -> bool {
    matches!(
        shape,
        QuestionShape::Decision(
            DecisionShape::Search(_)
                | DecisionShape::SearchPartition(_)
                | DecisionShape::SearchReplacement(_)
        )
    )
}

/// A copy shows its seat the board and the question the real game does, and each candidate
/// reaches the documented stop within the supplied budget.
#[test]
fn a_real_match_can_step_candidates_through_intermediate_questions() {
    let seed = 11;
    let selected = repository::selection();
    let pools = selfplay::pools(selected, false);
    let assumed = selfplay::decks(&pools, &mut ChaCha8Rng::seed_from_u64(seed));
    let hypothesis = Hypothesis::new(selected, &assumed).unwrap();
    let mut kinds = BTreeSet::new();
    let mut settled = BTreeSet::new();
    let outcome = selfplay::run_match(selected, &pools, seed, |game, question, step| {
        if step >= STEPS {
            return Ok(ControlFlow::Break(()));
        }
        let kind = kind(&question.shape);
        if !kinds.insert(kind.clone()) {
            return Ok(ControlFlow::Continue(()));
        }
        let viewer = question.actor;
        let observation = game
            .observe(viewer)
            .map_err(|_error| ("observation", kind.clone()))?;
        let wire = game
            .battle_input(
                viewer,
                &QuestionId::new(format!("q{step}")),
                repository::battle_references(),
            )
            .map_err(|_error| ("projection", kind.clone()))?;
        let stop = Stop::new(&observation, &question.shape, &wire)
            .ok_or_else(|| ("stop", kind.clone()))?
            .over(game);
        let root = match stop.speculate(&hypothesis, seed) {
            Ok(root) => root,
            Err(SpeculationError::HiddenChoice) if chooses_hidden_cards(&question.shape) => {
                return Ok(ControlFlow::Continue(()));
            }
            Err(_) => return Err(("hypothetical", kind)),
        };
        if root.observation().as_ref() != Some(&observation) {
            return Err(("projection", kind));
        }
        let listed = root
            .candidates(ANSWERS)
            .map_err(|_failure| ("candidates", kind.clone()))?;
        let mut meter = Meter::new(400);
        for (index, choice) in listed.choices.iter().enumerate() {
            let Some(taken) = root.step(choice, &mut meter) else {
                return Err(("step", format!("{kind}: answer {index} was not taken")));
            };
            if matches!(
                taken.kind,
                SubmissionKind::Rejected | SubmissionKind::EngineFault
            ) {
                return Err((
                    "step",
                    format!("{kind}: answer {index} was {:?}", taken.kind),
                ));
            }
            let at_window = matches!(
                taken.after.standing(),
                Standing::Asked {
                    question: QuestionShape::ActionWindow(_),
                    ..
                } | Standing::Finished { .. }
            );
            if taken.settled != at_window
                || (!taken.settled && meter.left() != 0 && !taken.returned)
            {
                return Err((
                    "step",
                    format!("{kind}: answer {index} stopped before a main action"),
                ));
            }
            if taken.settled {
                settled.insert(question.purpose);
            }
        }
        Ok(ControlFlow::Continue(()))
    });
    match outcome {
        MatchOutcome::Completed => {}
        MatchOutcome::MissingTriggerIcons => panic!("the test match could not start"),
        MatchOutcome::Failed(failure) => panic!("{} at step {}", failure["kind"], failure["step"]),
    }
    for required in [
        QuestionPurpose::MainAction,
        QuestionPurpose::QuickWindow,
        QuestionPurpose::RuleChoice,
    ] {
        assert!(
            settled.contains(&required),
            "no step reached a main action or the end from {required:?}"
        );
    }
}
