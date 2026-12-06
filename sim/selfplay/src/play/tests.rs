use super::{End, Limits, Source, Step, drive, play_seats, replay};
use crate::arena::Setup;
use crate::published::Published;
use crate::strategy::Kind;
use serde_json::Value;
use sve_battle_contract::{Answer, Command, OptionId, QuestionId, ReceiptResult, Seat};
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
            record,
        };
        let played = drive(
            published.arena(),
            0,
            setup.clone(),
            source,
            Limits::default(),
        );
        assert_eq!(played.record.steps, []);
        let End::Failed(failure) = played.end else {
            panic!("the next question has no answer")
        };
        assert_eq!(failure.kind, expected, "{}", failure.detail);
    }
}

/// The option a main-action step names, with its question.
fn window(step: &mut Step) -> Option<(QuestionId, &mut OptionId)> {
    if let Command::Answer {
        question_id,
        answer: Answer::ActionWindow { intent, .. },
    } = &mut step.command
    {
        Some((question_id.clone(), intent))
    } else {
        None
    }
}

/// Receipts, events and results do not tell two copies of one card apart; the recorded
/// command does.
#[test]
fn another_copy_played_is_a_match_by_its_commands_but_not_what_the_strategies_send() {
    let (published, setup) = copies();
    let (arena, limits, kinds) = (published.arena(), Limits::default(), [Kind::Basic; 2]);
    let played = play_seats(arena, 0, setup, kinds, limits);
    assert!(
        matches!(played.end, End::Finished { .. }),
        "{:?}",
        played.end
    );
    // The first card played is the first copy its seat holds; the next option is another.
    let mut other = played.record;
    let mut steps = other.steps.iter_mut().enumerate();
    let (at, (question, intent)) = steps
        .find_map(|(at, step)| Some((at, window(step)?)))
        .unwrap();
    assert_eq!(intent.as_str(), format!("{}:c0", question.as_str()));
    *intent = OptionId::new(format!("{}:c1", question.as_str()));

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
