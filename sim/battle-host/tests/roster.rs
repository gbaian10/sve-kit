//! Strategies the engine roster seats by name, as a Worker seats its opponent: on the
//! published synthetic match, with the public deck lists as their hypothesis.

#![expect(
    clippy::unwrap_used,
    reason = "A malformed synthetic fixture invalidates these tests."
)]

#[path = "support/fixture.rs"]
mod fixture;
#[path = "support/table.rs"]
mod table;

use serde_json::{Value, json};
use sve_battle_contract::{Command, Seat};
use sve_battle_host::load::LoadError;
use sve_battle_host::wire::viewer_of;
use sve_engine::game::player::{Hypothesis, SpeculationError, SubmissionKind, Viewer};
use sve_engine::policy::{
    BasicPolicy, Budget, Lookahead, PolicyFailure, RandomPolicy, Roster, Stop, Strategy, Thought,
};
use table::{Thinking, open, play, prepared};

/// Two lists in seat order, `[P1, P2]`, as the Worker passes the setup's decks.
fn lists(mains: [&[&str]; 2]) -> String {
    let deck = |main: &[&str]| json!({"construction":{"kind":"class","value":"ニュートラル"},"main":main,"evolve":[]});
    json!(mains.map(deck)).to_string()
}

/// The hypothesis of two eight-card decks of one card each, in seat order.
fn assumed(decks: [&str; 2]) -> Hypothesis {
    let [first, second] = decks.map(|card| [card; 8]);
    prepared().assume(&lists([&first, &second])).unwrap()
}

/// Answers nothing on the board, so nothing it holds is ever shown, from either seat.
struct PassiveAt(Viewer);

impl Strategy for PassiveAt {
    fn viewer(&self) -> Viewer {
        self.0
    }

    fn answer(&mut self, stop: &Stop<'_>) -> Result<Command, PolicyFailure> {
        Ok(Command::Answer {
            question_id: stop.wire().id.clone(),
            answer: fixture::passive(stop.wire()),
        })
    }

    fn submitted(&mut self, _command: &Command, _result: SubmissionKind) {}
}

fn applied(steps: &[Value]) -> bool {
    steps.iter().all(|step| step["result"] == "applied")
}

/// A roster seat is the strategy it names, built the same way: the same match, step by step,
/// at its own limits and at lowered ones, whichever seat it takes.
#[test]
fn a_roster_seat_plays_as_the_strategy_it_names() {
    let decks = ["test-t-anchor", "test-t-unused"];
    let lowered = Budget {
        edges: Some(1_000),
        candidates: None,
    };
    for seat in [Seat::P1, Seat::P2] {
        let viewer = viewer_of(seat);
        let kinds: [(Roster, Budget, Box<dyn Strategy>); 4] = [
            (
                Roster::Basic,
                Budget::default(),
                Box::new(BasicPolicy::new(viewer)),
            ),
            (
                Roster::Random,
                Budget::default(),
                Box::new(RandomPolicy::new(17, viewer)),
            ),
            (
                Roster::Lookahead,
                Budget::default(),
                Box::new(Lookahead::new(viewer, Some(assumed(decks)), 17)),
            ),
            (
                Roster::Lookahead,
                lowered,
                Box::new(Lookahead::new(viewer, Some(assumed(decks)), 17).limited(1_000, 64)),
            ),
        ];
        for (roster, budget, mut direct) in kinds {
            let mut seated = roster
                .seat_within(viewer, Some(assumed(decks)), 17, &budget)
                .unwrap();
            let opponent = |own: Viewer| -> Box<dyn Strategy> {
                Box::new(BasicPolicy::new(match own {
                    Viewer::P1 => Viewer::P2,
                    Viewer::P2 => Viewer::P1,
                }))
            };
            let mut other = opponent(viewer);
            let mut again = opponent(viewer);
            let order = |own: &mut dyn Strategy, opposed: &mut dyn Strategy| {
                let mut session = open(decks, "roster");
                if seat == Seat::P1 {
                    play(&mut session, &mut [own, opposed])
                } else {
                    play(&mut session, &mut [opposed, own])
                }
            };
            let by_roster = order(seated.as_mut(), other.as_mut());
            let by_hand = order(direct.as_mut(), again.as_mut());
            assert!(applied(&by_roster.0), "{roster:?} {seat:?}");
            assert_eq!(by_roster, by_hand, "{roster:?} at {seat:?}");
        }
    }
}

/// The hypothesis is the setup's decks in seat order whichever seat supposes: a one-step seat
/// deals the other seat's hidden cards from that seat's list, the first for P1 and the second
/// for P2, and its own from where they lie.
#[test]
fn a_supposing_seat_reads_the_other_list_by_seat() {
    let run = |decks: [&str; 2], at: Viewer, hypothesis: &str| {
        let mut session = open(decks, "seat-order");
        let mut thinking = Thinking::new(at, prepared().assume(hypothesis).unwrap(), 5);
        let mut basic = BasicPolicy::new(match at {
            Viewer::P1 => Viewer::P2,
            Viewer::P2 => Viewer::P1,
        });
        let (steps, _winner) = match at {
            Viewer::P1 => play(&mut session, &mut [&mut thinking, &mut basic]),
            Viewer::P2 => play(&mut session, &mut [&mut basic, &mut thinking]),
        };
        assert!(applied(&steps), "{steps:#?}");
        let thoughts = thinking.thoughts.iter().flatten().count();
        (thoughts, thinking.refused)
    };
    let both: &[&str] = &["test-t-anchor", "test-t-unused"];
    let (first_only, second_only) = (lists([both, &[]]), lists([&[], both]));
    // The supposing seat holds the unused card, the other seat the anchor.
    for (decks, at) in [
        (["test-t-anchor", "test-t-unused"], Viewer::P2),
        (["test-t-unused", "test-t-anchor"], Viewer::P1),
    ] {
        // The setup's own decks, as the Worker assumes them.
        let [first, second] = decks.map(|card| [card; 8]);
        // Only the other seat's list deals hidden cards: an empty one has nothing to deal.
        let (other_listed, own_listed) = match at {
            Viewer::P1 => (&second_only, &first_only),
            Viewer::P2 => (&first_only, &second_only),
        };
        for listed in [&lists([&first, &second]), other_listed] {
            let (thoughts, refused) = run(decks, at, listed);
            assert!(thoughts > 0, "{at:?} never thought");
            assert_eq!(refused, [], "{at:?}");
        }
        let (thoughts, refused) = run(decks, at, own_listed);
        assert_eq!(thoughts, 0, "{at:?}");
        assert!(
            !refused.is_empty()
                && refused
                    .iter()
                    .all(|refusal| *refusal == SpeculationError::Empty),
            "{refused:?}"
        );
    }
}

/// The opponent seat at P2 as the Worker's lowered budget seats it: two matches that differ
/// only in the cards P1 holds and never shows, under the same public lists and strategy seed,
/// are the same match to it, down to each think.
#[test]
fn a_lowered_one_step_seat_supposes_the_same_games_whatever_its_opponent_hides() {
    let public = {
        let mixed = ["test-t-anchor", "test-t-unused"].repeat(4);
        prepared()
            .assume(&lists([&mixed, &["test-t-anchor"; 8]]))
            .unwrap()
    };
    let watch = |hidden: &str| {
        let mut session = open([hidden, "test-t-anchor"], "kept-by-the-authority");
        let mut thinking = Thinking::new(Viewer::P2, public.clone(), 23);
        thinking.surveying = 4;
        thinking.inner = thinking.inner.limited(1_000, 64);
        let mut passive = PassiveAt(Viewer::P1);
        let (steps, winner) = play(&mut session, &mut [&mut passive, &mut thinking]);
        assert!(applied(&steps), "{steps:#?}");
        assert_eq!(thinking.refused, []);
        (
            thinking.shown,
            thinking.thoughts,
            thinking.surveyed,
            steps,
            winner,
        )
    };
    let (shown, thoughts, surveyed, steps, winner) = watch("test-t-anchor");
    let other = watch("test-t-unused");
    assert_eq!(shown, other.0);
    assert_eq!(thoughts, other.1);
    assert!(surveyed.iter().any(Option::is_some));
    assert_eq!(surveyed, other.2);
    assert_eq!((steps, winner), (other.3, other.4));
    let thoughts: Vec<&Thought> = thoughts.iter().flatten().collect();
    assert!(thoughts.len() > 2, "{}", thoughts.len());
    assert!(thoughts.iter().all(|thought| thought.meter.budget == 1_000));
    assert!(thoughts.iter().any(|thought| thought.meter.edges > 0));
}

#[test]
fn a_hypothesis_is_refused_with_the_stable_code_of_its_stage() {
    let code = |decks: &str| prepared().assume(decks).err().map(LoadError::code);
    let anchor: &[&str] = &["test-t-anchor"];
    let absent: &[&str] = &["test-t-absent"];
    assert_eq!(code(&lists([anchor, anchor])), None);
    // Two lists, in seat order, and nothing else.
    assert_eq!(code("{}"), Some("format"));
    assert_eq!(
        code(&format!("[{}]", lists([anchor, anchor]))),
        Some("format")
    );
    assert_eq!(code(r#"[{"main":[]},{"main":[]}]"#), Some("deck_format"));
    assert_eq!(code(&lists([anchor, absent])), Some("deck_printing"));
}
