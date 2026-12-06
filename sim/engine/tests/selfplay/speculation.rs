//! Hypothetical copies and their one-step branches on real cards, at the stops of seeded
//! matches.
//!
//! ```bash
//! python3 .github/ci/rust_tests.py test --locked -p sve-engine --lib speculation::tests
//! ```

use super::{Hypothesis, SpeculationError};
use crate::game::player::{MainIntentKind, QuestionShape, SubmissionKind, Viewer};
use crate::game::selfplay::MatchOutcome;
use crate::game::{repository, selfplay};
use crate::policy::{BasicPolicy, Choice, Meter, Speculation, Standing, Stop, THINK_EDGES};
use alloc::collections::BTreeSet;
use core::ops::ControlFlow;
use rand::SeedableRng as _;
use rand_chacha::ChaCha8Rng;
use sve_battle_contract::QuestionId;

/// Main action windows whose actions are stepped.
const WINDOWS: u32 = 6;
/// Actions stepped at each window besides ending the turn.
const ANSWERS: usize = 3;
/// Submissions after which a match has shown enough stops.
const STEPS: usize = 200;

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

const fn other(viewer: Viewer) -> Viewer {
    match viewer {
        Viewer::P1 => Viewer::P2,
        Viewer::P2 => Viewer::P1,
    }
}

const fn ends_turn(choice: &Choice) -> bool {
    matches!(
        choice,
        Choice::MainAction { intent, .. } if matches!(intent.kind, MainIntentKind::EndPhase)
    )
}

/// The turn after `end` as [`Speculation::step`] is documented to play it, one answer at a
/// time: the default answer to every question that is no main action, and the basic policy's
/// choice of the other seat's main actions. Also how many main actions that seat took.
fn played_out(
    root: &Speculation,
    viewer: Viewer,
    end: &Choice,
    meter: &mut Meter,
) -> Result<(Speculation, u32), String> {
    let mut branch = root.branch(meter);
    if branch.advance(end, meter) != Some(SubmissionKind::Applied) {
        return Err("ending the turn was not applied".into());
    }
    let mut policy = BasicPolicy::new(other(viewer));
    let mut actions = 0_u32;
    loop {
        if !branch.settle(meter).0 {
            return Err("a default answer was not taken".into());
        }
        let Standing::Asked { actor, question } = branch.standing() else {
            return Ok((branch, actions));
        };
        if actor == viewer {
            return Ok((branch, actions));
        }
        let turn = branch
            .observation()
            .ok_or("the branch shows no board")?
            .turn;
        let choice = policy
            .decide(turn, &question)
            .map_err(|failure| format!("{failure:?}"))?;
        let taken = branch.advance(&choice, meter).ok_or("the budget ran out")?;
        policy.record_submission(&choice, taken);
        actions = actions.saturating_add(1);
    }
}

/// Step the actions of one main action window: whether one of them stayed within the turn,
/// and how many main actions the other seat took once the turn ended.
fn step_window(root: &Speculation, viewer: Viewer) -> Result<(bool, u32), String> {
    let mut meter = Meter::new(THINK_EDGES);
    let listed = root
        .candidates(64)
        .map_err(|failure| format!("{failure:?}"))?;
    let mut within = false;
    for choice in listed
        .choices
        .iter()
        .filter(|choice| !ends_turn(choice))
        .take(ANSWERS)
    {
        let taken = root
            .step(choice, &mut meter)
            .ok_or("an action was not taken")?;
        if matches!(
            taken.kind,
            SubmissionKind::Rejected | SubmissionKind::EngineFault
        ) || !taken.settled
        {
            return Err(format!("an action was {:?}", taken.kind));
        }
        match taken.after.standing() {
            Standing::Asked {
                actor,
                question: QuestionShape::ActionWindow(_),
            } if actor == viewer => within = true,
            Standing::Finished { .. } => {}
            Standing::Asked { .. } | Standing::Fault => {
                return Err("an action stopped elsewhere".into());
            }
        }
    }
    let end = listed
        .choices
        .iter()
        .find(|choice| ends_turn(choice))
        .ok_or("no action ends the turn")?;
    let mut by_hand = Meter::new(THINK_EDGES);
    let (expected, actions) = played_out(root, viewer, end, &mut by_hand)?;
    let mut stepping = Meter::new(THINK_EDGES);
    let ended = root
        .step(end, &mut stepping)
        .ok_or("ending the turn was not taken")?;
    let same = ended.settled
        && ended.after.standing() == expected.standing()
        && ended.after.observation() == expected.observation()
        && stepping == by_hand;
    if !same {
        return Err("the step played another turn".into());
    }
    Ok((within, actions))
}

/// Only where its seat chooses a main action is a position copied. From there each action is
/// carried to where the seat next chooses one: within the turn, or across the other seat's
/// whole turn, which the basic policy plays.
#[test]
fn a_real_match_steps_main_actions_to_the_seats_next_main_action() {
    let seed = 11;
    let selected = repository::selection();
    let pools = selfplay::pools(selected, false);
    let assumed = selfplay::decks(&pools, &mut ChaCha8Rng::seed_from_u64(seed));
    let hypothesis = Hypothesis::new(selected, &assumed).unwrap();
    let mut refused = BTreeSet::new();
    let mut windows = 0_u32;
    let mut within = false;
    let mut most = 0_u32;
    let outcome = selfplay::run_match(selected, &pools, seed, |game, question, step| {
        if step >= STEPS || windows >= WINDOWS {
            return Ok(ControlFlow::Break(()));
        }
        let kind = kind(&question.shape);
        let main = matches!(question.shape, QuestionShape::ActionWindow(_));
        if !main && refused.contains(&kind) {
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
        let mut meter = Meter::new(THINK_EDGES);
        let root = stop.speculate(&hypothesis, seed, &mut meter);
        if !main {
            // Part-way through a procedure, a copy would keep what the procedure holds.
            return if matches!(root, Err(SpeculationError::Unsettled)) && meter.copies == 0 {
                refused.insert(kind);
                Ok(ControlFlow::Continue(()))
            } else {
                Err(("refusal", kind))
            };
        }
        windows = windows.saturating_add(1);
        let root = root.map_err(|_refusal| ("hypothetical", kind.clone()))?;
        if root.observation().as_ref() != Some(&observation) || meter.copies != 1 {
            return Err(("projection", kind));
        }
        let (stayed, actions) =
            step_window(&root, viewer).map_err(|failure| ("step", format!("{kind}: {failure}")))?;
        within |= stayed;
        most = most.max(actions);
        Ok(ControlFlow::Continue(()))
    });
    match outcome {
        MatchOutcome::Completed => {}
        MatchOutcome::MissingTriggerIcons => panic!("the test match could not start"),
        MatchOutcome::Failed(failure) => panic!("{} at step {}", failure["kind"], failure["step"]),
    }
    assert_eq!(
        windows, WINDOWS,
        "the match ended before enough main actions"
    );
    assert!(within, "no action stayed within its turn");
    // Ending the turn waited out a turn in which the other seat did more than end it.
    assert!(most >= 2, "the other seat took at most {most} main actions");
    assert!(
        refused.len() >= 3,
        "too few kinds of stop were refused: {refused:?}"
    );
}
