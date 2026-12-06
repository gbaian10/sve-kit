#[path = "../../../battle-host/tests/support/play_copy.rs"]
mod play_copy;

use super::{
    End, Limits, Source, Step, Validation, diverged, drive, play_refereed, play_seats, replay,
};
use crate::arena::{Arena, Assume, Setup};
use crate::pool::Pools;
use crate::published::Published;
use crate::strategy::Kind;
use alloc::collections::{BTreeMap, BTreeSet};
use play_copy::PlayCopy;
use serde_json::Value;
use sve_battle_contract::question::QuestionUse;
use sve_battle_contract::{Command, ReceiptResult, Seat};
use sve_engine::game::player::{SubmissionKind, Viewer};
use sve_engine::policy::{PolicyFailure, Stop, Strategy};

struct Exhausted;

impl Strategy for Exhausted {
    fn viewer(&self) -> Viewer {
        Viewer::P1
    }

    fn answer(&mut self, _stop: &Stop<'_>) -> Result<Command, PolicyFailure> {
        Err(PolicyFailure::SearchExhausted)
    }

    fn submitted(&mut self, _command: &Command, _result: SubmissionKind) {
        panic!("an exhausted strategy did not submit");
    }
}

/// The host tests' synthetic match: each deck is eight copies of one card.
fn copies() -> (Published, Setup) {
    let (inputs, programs): (Value, String) = serde_json::from_str(include_str!(
        "../../../battle-host/tests/fixtures/published-battle.json"
    ))
    .unwrap();
    let published = Published::new(&inputs.to_string(), &programs).unwrap();
    (published, copies_setup())
}

fn copies_setup() -> Setup {
    let deck = serde_json::json!({"construction":{"kind":"class","value":"ニュートラル"},
        "main":vec!["test-t-anchor"; 8],"evolve":[]});
    serde_json::from_value(serde_json::json!({
        "decks":[deck, deck],"first_chooser":"p1","seed":"opening","control":["player","player"],
        "max_submissions":0_u8
    }))
    .unwrap()
}

fn unopened_arena(assume: Option<Assume>) -> Arena {
    Arena {
        open: Box::new(|_| Err("never opened".into())),
        assume,
        pools: Pools::new(Vec::new(), &BTreeSet::new()),
        lineup: None,
        printings: BTreeMap::new(),
        numbers: BTreeMap::new(),
    }
}

#[test]
fn a_missing_answer_diverges_only_when_the_record_has_a_submission() {
    let (published, setup) = copies();
    let opening = [Step {
        seat: Seat::P1,
        command: Command::Concede,
        result: ReceiptResult::Applied,
    }];
    for (record, expected) in [(None, "no_answer"), (Some(opening.iter()), "replay")] {
        let source = Source::Seats {
            kinds: [Kind::Basic; 2],
            seats: [Box::new(Exhausted), Kind::Basic.seat(Seat::P2, 0)],
            first_player: None,
            record,
        };
        let played = drive(
            published.arena(),
            0,
            setup.clone(),
            source,
            Limits::default(),
            Validation::Full,
        );
        assert_eq!(played.record.steps, []);
        let End::Failed(failure) = played.end else {
            panic!("the next question has no answer")
        };
        assert_eq!(failure.kind, expected, "{}", failure.detail);
        // Only the missing answer names the seat that was asked and what it was asked.
        let asked = (expected == "no_answer").then_some((Seat::P1, QuestionUse::FirstPlayer));
        assert_eq!(failure.seat.zip(failure.usage), asked);
    }
}

/// Receipts, events and results do not tell two copies of one card apart; the recorded
/// command does.
#[test]
fn another_copy_played_is_a_match_by_its_commands_but_not_what_the_strategies_send() {
    let (published, setup) = copies();
    let (arena, limits, kinds) = (published.arena(), Limits::default(), [Kind::Basic; 2]);
    let played = play_seats(arena, 0, setup.clone(), kinds, limits);
    assert!(
        matches!(played.end, End::Finished { .. }),
        "{:?}",
        played.end
    );
    let with_other_copy = drive(
        arena,
        0,
        setup,
        Source::Seats {
            kinds,
            seats: [
                Box::new(PlayCopy::new(Viewer::P1, 1)),
                Kind::Basic.seat(Seat::P2, 0),
            ],
            first_player: None,
            record: None,
        },
        limits,
        Validation::Full,
    );
    assert_eq!(with_other_copy.end, played.end);
    // Substitute just the command for the other copy the seat was offered.
    let mut other = played.record;
    let at = other
        .steps
        .iter()
        .zip(&with_other_copy.record.steps)
        .position(|(original, alternate)| original.command != alternate.command)
        .unwrap();
    other.steps[at].command = with_other_copy.record.steps[at].command.clone();

    // By its commands alone that is a match too: every receipt is the recorded one.
    other.strategies = None;
    let replayed = replay(arena, &other, limits);
    assert!(
        matches!(replayed.end, End::Finished { .. }),
        "{:?}",
        replayed.end
    );
    // The strategies it names do not send it, and the replay says where.
    other.strategies = Some(kinds);
    let End::Failed(failure) = replay(arena, &other, limits).end else {
        panic!("the basic policy plays the first copy it holds")
    };
    assert_eq!(
        (failure.kind, failure.detail),
        (
            "replay",
            format!("step {at} is not the submission the record states")
        )
    );
}

/// A seat that supposes hidden cards assumes the decks of its setup, admitted by the arena
/// from the public catalogue.
#[test]
fn a_one_step_seat_is_seated_only_where_the_arena_assumes_decks() {
    let (published, setup) = copies();
    let (arena, limits) = (published.arena(), Limits::default());
    let kinds = [Kind::Lookahead; 2];
    let played = play_seats(arena, 0, setup.clone(), kinds, limits);
    assert!(
        matches!(played.end, End::Finished { .. }),
        "{:?}",
        played.end
    );
    assert_eq!(played.record.strategies, Some(kinds));
    assert_eq!(diverged(arena, &played, limits), None);

    let opens_only = unopened_arena(None);
    for unseated in [
        play_seats(&opens_only, 0, setup, kinds, limits),
        replay(&opens_only, &played.record, limits),
    ] {
        let End::Failed(failure) = unseated.end else {
            panic!("the seat has nothing to suppose from")
        };
        assert_eq!(
            (failure.kind, failure.detail.as_str()),
            ("strategy", "this arena assumes no decks")
        );
        assert_eq!(unseated.record.steps, []);
    }
}

#[test]
fn an_unseated_scheduled_match_keeps_its_first_player_and_limits_on_replay() {
    let arena = unopened_arena(Some(Box::new(|_| Err("assumed decks refused".into()))));
    let limits = Limits {
        decisions: 7,
        ..Limits::default()
    };
    let played = play_refereed(
        &arena,
        42,
        copies_setup(),
        [Kind::Basic, Kind::Lookahead],
        Seat::P2,
        limits,
    );
    let End::Failed(failure) = &played.end else {
        panic!("the assumed decks were refused")
    };
    assert_eq!(
        (failure.kind, failure.detail.as_str()),
        ("strategy", "assumed decks refused")
    );
    assert_eq!(played.record.first_player, Some(Seat::P2));
    assert_eq!(played.record.limits, Some(limits));
    let replayed = replay(&arena, &played.record, Limits::default());
    assert_eq!(replayed.record, played.record);
    assert_eq!(replayed.end, played.end);
}

#[test]
fn a_panicking_deck_assumption_only_fails_its_match() {
    let arena = unopened_arena(Some(Box::new(|_| panic!("assumption panic"))));
    let played = play_refereed(
        &arena,
        42,
        copies_setup(),
        [Kind::Lookahead, Kind::Basic],
        Seat::P2,
        Limits::default(),
    );
    let replayed = replay(&arena, &played.record, Limits::default());
    assert_eq!(replayed.end, played.end);
    assert_eq!(replayed.record, played.record);
    let End::Failed(failure) = played.end else {
        panic!("deck admission panicked")
    };
    assert_eq!(
        (failure.kind, failure.detail.as_str()),
        ("panic", "assumption panic")
    );
    assert_eq!(played.record.steps, []);
}
