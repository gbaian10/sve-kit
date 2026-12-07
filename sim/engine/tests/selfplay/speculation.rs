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
    let turn = root.observation().ok_or("the root shows no board")?.turn;
    let mut within = false;
    for choice in listed.choices.iter().filter(|choice| !ends_turn(choice)) {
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
            } if actor == viewer => {
                if taken
                    .after
                    .observation()
                    .is_none_or(|board| board.turn != turn)
                {
                    return Err("an action skipped its seat's same-turn window".into());
                }
                within = true;
            }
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

#[test]
fn a_card_tracked_in_the_other_hand_has_no_private_slot_in_a_deal() {
    use crate::game::player::{DeckConstruction, Input, PlayerDeck};
    use crate::game::{Frame, Game};
    use serde_json::{Value, json};
    let selected = repository::selection();
    let own = Viewer::P1;
    let position = json!({
        "history":"explicit", "turn":{"active":"P1","first_player":"P1","phase":"main","elapsed_turns":{"P1":4_u8,"P2":4_u8}},
        "players":{
            "P1":{"leader":{"life":20_u8},"pp":{"current":5_u8,"max":5_u8},"zones":{"deck":[{"id":"own-next","card":"BP01-171"}]}},
            "P2":{"leader":{"life":20_u8},"pp":{"current":5_u8,"max":5_u8},"zones":{
                "hand":[{"id":"early","card":"BP01-171"}],"field":[{"id":"known","card":"BP01-037"}],
                "deck":[{"id":"late","card":"BP01-171"},{"id":"next","card":"BP01-171"}]}}
        }
    });
    let mut game = Game::from_selected_effects(
        selected.clone(),
        &position,
        &Value::Null,
        &Value::Null,
        "public-hand-member",
    )
    .unwrap();
    let frame = Frame {
        controller: "P2".into(),
        ..Frame::default()
    };
    game.move_objects(&["known".into()], "hand", None, None, &frame)
        .unwrap();
    game.move_objects(&["late".into()], "hand", None, None, &frame)
        .unwrap();
    let decks = [
        vec!["BP01-171"],
        vec!["BP01-037", "BP01-171", "BP01-171", "BP01-171"],
    ]
    .map(|list| PlayerDeck {
        construction: DeckConstruction::Class("ニュートラル".into()),
        main: list.into_iter().map(str::to_owned).collect(),
        evolve: Vec::new(),
    });
    let hypothesis = Hypothesis::new(selected, &decks).unwrap();
    let inspect = |duplicate: &str| {
        let mut game = game.clone();
        game.discard(&[duplicate.into()], &frame).unwrap();
        let Input::Question(question) = game.input(own) else {
            panic!("expected a main action");
        };
        let observation = game.observe(own).unwrap();
        let wire = game
            .battle_input(
                own,
                &QuestionId::new("hand".into()),
                repository::battle_references(),
            )
            .unwrap();
        let stop = Stop::new(&observation, &question.shape, &wire)
            .unwrap()
            .over(&game);
        let mut meter = Meter::new(100);
        let root = stop.speculate(&hypothesis, 37, &mut meter).unwrap();
        let end = root
            .candidates(64)
            .unwrap()
            .choices
            .into_iter()
            .find(ends_turn)
            .unwrap();
        let taken = root.step(&end, &mut meter).unwrap();
        assert!(taken.settled);
        (
            observation,
            question.shape,
            taken.after.observation().unwrap(),
            meter,
        )
    };
    let early = inspect("early");
    let late = inspect("late");
    assert!(
        early.0 == late.0 && early.1 == late.1,
        "the seat sees the same hand and stop"
    );
    assert!(
        early.2 == late.2 && early.3 == late.3,
        "the other seat played from its real private hand order"
    );
}

#[test]
fn tracking_an_opposing_hand_card_does_not_reveal_its_private_state_to_a_deal() {
    use crate::game::Game;
    use crate::game::object_state::{Flag, ObjectText};
    use crate::game::player::{DeckConstruction, PlayerDeck};
    use crate::ir::Posture;
    use serde_json::{Value, json};

    let selected = repository::selection();
    let setup = json!({
        "history":"explicit", "turn":{"active":"P1","first_player":"P1","phase":"main","elapsed_turns":{"P1":4_u8,"P2":4_u8}},
        "players":{
            "P1":{"leader":{"life":20_u8},"pp":{"current":5_u8,"max":5_u8},"zones":{"deck":[{"id":"draw","card":"BP01-171"}]}},
            "P2":{"leader":{"life":20_u8},"pp":{"current":5_u8,"max":5_u8},"zones":{"hand":[{"id":"tracked","card":"BP01-171"}]}}
        }
    });
    let mut game = Game::from_selected_effects(
        selected.clone(),
        &setup,
        &Value::Null,
        &Value::Null,
        "tracked-card",
    )
    .unwrap();
    game.learn("P1", "tracked", true).unwrap();
    let decks = [(); 2].map(|()| PlayerDeck {
        construction: DeckConstruction::Class("ニュートラル".into()),
        main: vec!["BP01-171".into()],
        evolve: vec![],
    });
    let assumed = Hypothesis::new(selected, &decks).unwrap();
    let seen = game.observe(Viewer::P1).unwrap();
    let known = game.observed_card(Viewer::P1, "tracked").unwrap();
    assert!(known.properties.state.is_none());
    for acted in [false, true] {
        game.object_mut("tracked")
            .unwrap()
            .state
            .set_flag(Flag::Acted, acted);
        assert_eq!(game.observe(Viewer::P1).unwrap(), seen);
        let deal = game.hypothetical(Viewer::P1, &assumed, 37).unwrap();
        assert_eq!(deal.observed_card(Viewer::P1, "tracked").unwrap(), known);
        let card = deal.observed_card(Viewer::P2, "tracked").unwrap();
        assert_eq!(card.properties.state.unwrap().posture, Posture::Standing);
    }
    game.object_mut("tracked")
        .unwrap()
        .state
        .set_text(ObjectText::CardType, "スペル");
    let changed = game.observed_card(Viewer::P1, "tracked").unwrap();
    assert_ne!(changed.properties.kind, known.properties.kind);
    let deal = game.hypothetical(Viewer::P1, &assumed, 37).unwrap();
    assert_eq!(deal.observed_card(Viewer::P1, "tracked").unwrap(), changed);
}

#[test]
fn a_hypothetical_attack_keeps_live_rule_history_without_publishing_events() {
    use crate::game::Game;
    use crate::game::player::observation::HistoryEvent;
    use crate::game::player::{DeckConstruction, PlayerDeck};
    use serde_json::{Value, json};

    let selected = repository::selection();
    let input = json!({
        "history":"explicit", "turn":{"active":"P1","first_player":"P1","phase":"main","elapsed_turns":{"P1":4_u8,"P2":4_u8}},
        "players":{
            "P1":{"leader":{"life":20_u8},"pp":{"current":0_u8,"max":0_u8},"zones":{"field":[{"id":"attacker","card":"BP01-037"}]}},
            "P2":{"leader":{"life":20_u8},"pp":{"current":0_u8,"max":0_u8},"zones":{}}
        }
    });
    let mut live = Game::from_selected_effects(
        selected.clone(),
        &input,
        &Value::Null,
        &Value::Null,
        "attack-facts",
    )
    .unwrap();
    let decks = [
        PlayerDeck {
            construction: DeckConstruction::Class("ニュートラル".into()),
            main: vec!["BP01-037".into()],
            evolve: vec![],
        },
        PlayerDeck {
            construction: DeckConstruction::Class("ニュートラル".into()),
            main: vec!["BP01-171".into()],
            evolve: vec![],
        },
    ];
    let assumed = Hypothesis::new(selected, &decks).unwrap();
    live.advance_player_input();
    let mut branch = live.hypothetical(Viewer::P1, &assumed, 37).unwrap();
    let attack = json!({"do":"attack","attacker":"attacker","target":"P2.leader"});
    let live_step = live.internal_rule_action(&attack).unwrap();
    let branch_step = branch.internal_rule_action(&attack).unwrap();
    assert_eq!(live_step.outcome, "resolved");
    assert_eq!(branch_step.outcome, live_step.outcome);
    assert!(
        live_step
            .events
            .iter()
            .any(|event| event.get("kind").and_then(Value::as_str) == Some("攻撃"))
    );
    assert_eq!(branch_step.events, Vec::<Value>::new());

    live.advance_player_input();
    branch.advance_player_input();
    let attacks = |game: &Game| {
        game.observe(Viewer::P1)
            .unwrap()
            .history
            .subjects
            .into_iter()
            .filter(|fact| fact.event == HistoryEvent::Attack)
            .map(|mut fact| {
                fact.current = None;
                fact
            })
            .collect::<Vec<_>>()
    };
    let live_attacks = attacks(&live);
    assert_eq!(live_attacks.len(), 1);
    assert_eq!(attacks(&branch), live_attacks);
    assert!(live.events(Viewer::P1, None).unwrap().count() > 0);
    assert_eq!(branch.events(Viewer::P1, None).unwrap().count(), 0);
}

#[test]
fn a_deferred_quick_window_projects_and_accepts_the_eager_option() {
    use crate::game::Game;
    use crate::game::player::{
        Answer, Command, DecisionShape, DeckConstruction, Input, PlayerDeck,
    };
    use serde_json::{Value, json};

    let selected = repository::selection();
    let input = json!({
        "history":"explicit",
        "turn":{"active":"P2","first_player":"P2","phase":"main","elapsed_turns":{"P1":4_u8,"P2":4_u8}},
        "players":{
            "P1":{"leader":{"life":20_u8},"pp":{"current":5_u8,"max":5_u8},
                "zones":{"hand":[{"id":"quick","card":"BP01-056"}],
                         "deck":[{"id":"draw","card":"BP01-171"}]}},
            "P2":{"leader":{"life":20_u8},"pp":{"current":1_u8,"max":1_u8},"zones":{}}
        }
    });
    let mut live = Game::from_selected_effects(
        selected.clone(),
        &input,
        &Value::Null,
        &Value::Null,
        "deferred-quick",
    )
    .unwrap();
    let deck = |main: &[&str]| PlayerDeck {
        construction: DeckConstruction::Class("ニュートラル".into()),
        main: main.iter().map(|card| (*card).to_owned()).collect(),
        evolve: vec![],
    };
    let hypothesis = Hypothesis::new(
        selected,
        &[deck(&["BP01-056", "BP01-056"]), deck(&["BP01-171"])],
    )
    .unwrap();
    live.advance_player_input();
    let mut deferred = live.hypothetical(Viewer::P2, &hypothesis, 37).unwrap();
    deferred
        .internal_rule_action(&json!({"do":"end-phase"}))
        .unwrap();
    let mut eager = deferred.clone();
    eager.internal_quick_choice().unwrap().unwrap();
    eager.advance_player_input();
    deferred.advance_player_input();
    assert_eq!(deferred.input(Viewer::P2), eager.input(Viewer::P2));
    let eager_input = eager.input(Viewer::P1);
    assert_eq!(deferred.input(Viewer::P1), eager_input);
    let Input::Question(question) = eager_input else {
        panic!("the other seat gets the Quick question");
    };
    let QuestionShape::Decision(DecisionShape::Quick { options, .. }) = question.shape else {
        panic!("expected a Quick window");
    };
    assert_eq!(options.len(), 1);
    let answer = Command::Answer {
        token: question.token,
        answer: Answer::Quick(Some(options[0].handle)),
    };
    let expected = eager.submit_player(Viewer::P1, answer.clone());
    let result = deferred.submit_player(Viewer::P1, answer);
    assert_eq!(expected.kind, SubmissionKind::Applied);
    assert_eq!(result.kind, expected.kind);
    assert_eq!(result.input, expected.input);
    for viewer in [Viewer::P1, Viewer::P2] {
        assert_eq!(
            deferred.observe(viewer).unwrap(),
            eager.observe(viewer).unwrap()
        );
    }
}
