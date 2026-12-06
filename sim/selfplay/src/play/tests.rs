#[path = "../../../battle-host/tests/support/play_copy.rs"]
mod play_copy;

use super::{End, Limits, Source, Step, Validation, drive, play_seats, replay};
use crate::arena::Setup;
use crate::published::Published;
use crate::strategy::Kind;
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
    let deck = serde_json::json!({"construction":{"kind":"class","value":"ニュートラル"},
        "main":vec!["test-t-anchor"; 8],"evolve":[]});
    let setup = serde_json::from_value::<Setup>(serde_json::json!({
        "decks":[deck, deck],"first_chooser":"p1","seed":"opening","control":["player","player"],
        "max_submissions":0_u8
    }))
    .unwrap();
    (published, setup)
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
