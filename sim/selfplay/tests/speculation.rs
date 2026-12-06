//! One-step seats on the public card inputs: real cards, their hidden zones and a match.
//!
//! Failures name stops by position only: a stop's text holds card names.

#![expect(
    clippy::unwrap_used,
    reason = "Missing or malformed generated inputs invalidate this test."
)]

#[path = "../../battle-host/tests/support/fixture.rs"]
mod fixture;

#[path = "support/public_cards.rs"]
mod public_cards;

#[path = "../../engine/tests/support/rule_fixtures.rs"]
mod rule_fixtures;

#[path = "../../battle-host/tests/support/table.rs"]
mod table;

use public_cards::{arena, inputs};
use std::sync::{Barrier, LazyLock};
use std::thread;
use sve_battle_contract::{RequestId, Seat};
use sve_engine::game::player::Viewer;
use sve_engine::policy::{Strategy, Thought};
use sve_selfplay::arena::{Arena, Setup};
use sve_selfplay::play::{End, Limits, diverged, play, play_seats};
use sve_selfplay::strategy::Kind;
use table::{Passive, Survey, Thinking, absorb, asked, everything_shown};

static ARENA: LazyLock<Arena> = LazyLock::new(|| arena(inputs()));

/// One stop of the first seat: what it was shown, what its think found and what a survey of
/// its supposed game found. Only a main action has a think and a survey.
type Seen = (String, Option<Thought>, Option<Survey>);

/// What a one-step first seat met at its first `stops` stops, against a seat that never shows
/// a card.
fn first_stops(arena: &Arena, setup: &Setup, stops: usize) -> Vec<Seen> {
    let mut session = (arena.open)(setup).unwrap();
    let assumed = (arena.assume.as_ref().unwrap())(&setup.decks).unwrap();
    let mut active = Thinking::new(Viewer::P1, assumed, 5);
    // Few answers a stop keep a debug build's think short; the order they are cut in is fixed.
    // A step's value is everything the seat would be shown after it.
    active.inner = active.inner.limited(400, 6).valuing(everything_shown);
    active.surveying = 6;
    let mut passive = Passive;
    let mut latest = [None, None];
    absorb(&session.start(), &mut latest);
    for request in 0_u32.. {
        let Some((seat, _)) = asked(&latest).filter(|_| active.shown.len() < stops) else {
            break;
        };
        let strategy: &mut dyn Strategy = match seat {
            Seat::P1 => &mut active,
            Seat::P2 => &mut passive,
        };
        let request = RequestId::new(format!("r{request}"));
        let consulted = session.consult(seat, request, strategy).unwrap();
        absorb(&consulted.deliveries, &mut latest);
    }
    assert_eq!(active.refused, [], "a stop could not be supposed");
    let found = active.thoughts.into_iter().zip(active.surveyed);
    active
        .shown
        .into_iter()
        .zip(found)
        .map(|(shown, (thought, surveyed))| (shown, thought, surveyed))
        .collect()
}

/// Stops both seats were shown alike, from the first one on.
fn alike(left: &[Seen], right: &[Seen]) -> usize {
    left.iter()
        .zip(right)
        .take_while(|(here, there)| here.0 == there.0)
        .count()
}

/// The same candidates, values, choice and count, and the same supposed games: whatever a
/// step leads to, down to the question the other seat is supposed to be asked.
fn same_findings(left: &[Seen], right: &[Seen]) {
    for (index, (here, there)) in left.iter().zip(right).enumerate() {
        let (same_think, same_game) = (here.1 == there.1, here.2 == there.2);
        assert!(same_think, "the think at stop {index} differs");
        assert!(same_game, "the supposed game at stop {index} differs");
    }
}

#[test]
fn simultaneous_matches_can_speculate_on_the_same_new_decks() {
    let opening = Limits {
        decisions: 1,
        ..Limits::default()
    };
    let mut setup = play(&ARENA, 71, opening).record.setup;
    // The setup above already selected its decks. A new order is a fresh selection key.
    setup.decks[0].main.rotate_left(1);
    let start = Barrier::new(2);
    thread::scope(|threads| {
        let inspect = || {
            start.wait();
            first_stops(&ARENA, &setup, 8)
        };
        let second = threads.spawn(inspect);
        let first = inspect();
        let second = second.join().unwrap();
        assert!(
            first.iter().any(|(_, think, _)| think.is_some()),
            "a main window must be sampled"
        );
        assert_eq!(first.len(), second.len());
        same_findings(&first, &second);
    });
}

/// Real decks hold many different cards, so what a seat cannot see really differs between
/// these matches: the cards the other seat holds, and the order of its own deck.
#[test]
fn hidden_cards_change_nothing_a_one_step_seat_finds() {
    const STOPS: usize = 12;
    let opening = Limits {
        decisions: 1,
        ..Limits::default()
    };
    let setup = play(&ARENA, 1, opening).record.setup;
    let seen = first_stops(&ARENA, &setup, STOPS);
    assert_eq!(seen.len(), STOPS);
    let thought: Vec<&Thought> = seen.iter().filter_map(|stop| stop.1.as_ref()).collect();
    assert!(
        thought.len() > 3,
        "{} stops were thought over",
        thought.len()
    );
    assert!(thought.iter().any(|found| found.candidates.len() > 2));
    assert!(
        thought
            .iter()
            .any(|found| found.meter.edges > found.meter.copies)
    );
    // Every listed answer was one the rules took.
    assert!(thought.iter().all(|found| found.meter.rejected == 0));

    // The other seat's cards are dealt to it in another order: it holds other cards.
    let mut other_hand = setup.clone();
    other_hand.decks[1].main.reverse();
    assert_ne!(other_hand.decks[1].main, setup.decks[1].main);
    let against_other_hand = first_stops(&ARENA, &other_hand, STOPS);
    assert_eq!(alike(&seen, &against_other_hand), STOPS);
    same_findings(&seen, &against_other_hand);

    // Its own deck lies in another order. Exchanging two cards it has not met leaves it shown
    // the same stops until it meets one of them, and until then it must find the same: also
    // when that card lies near the top, where one step of a supposed game draws it.
    let main = &setup.decks[0].main;
    let (mut soon_met, mut never_met) = (0_u32, 0_u32);
    let ends = (0..main.len()).zip((0..main.len()).rev());
    for (low, high) in ends.take_while(|(low, high)| low < high) {
        if main[low] == main[high] || (soon_met > 0 && never_met > 0) {
            continue;
        }
        let mut other_order = setup.clone();
        other_order.decks[0].main.swap(low, high);
        let with_other_order = first_stops(&ARENA, &other_order, STOPS);
        let shared = alike(&seen, &with_other_order);
        same_findings(&seen[..shared], &with_other_order[..shared]);
        match shared {
            // One of the two was in the opening hand.
            0 => {}
            STOPS => never_met += 1,
            _ => soon_met += 1,
        }
    }
    assert!(
        soon_met > 0,
        "no exchange reached a card the seat soon drew"
    );
    assert!(never_met > 0, "no exchange stayed out of the seat's sight");
}

#[test]
fn a_one_step_seat_plays_real_cards_and_replays() {
    let limits = Limits {
        decisions: 40,
        ..Limits::default()
    };
    let setup = play(
        &ARENA,
        2,
        Limits {
            decisions: 1,
            ..limits
        },
    )
    .record
    .setup;
    let played = play_seats(&ARENA, 2, setup, [Kind::Lookahead, Kind::Basic], limits);
    let stopped = match &played.end {
        End::Finished { .. } => true,
        End::Failed(failure) => failure.kind == "decision_limit",
    };
    assert!(stopped, "{:?}", played.end);
    assert_eq!(
        played.record.strategies,
        Some([Kind::Lookahead, Kind::Basic])
    );
    // The seat's streams are its own: the same match again gives the same answers.
    assert_eq!(diverged(&ARENA, &played, limits), None);
    // It does not answer as the basic policy would have.
    let baseline = play_seats(
        &ARENA,
        2,
        played.record.setup.clone(),
        [Kind::Basic; 2],
        limits,
    );
    assert_ne!(baseline.record.steps, played.record.steps);
}
