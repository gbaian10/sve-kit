use super::{End, Limits, Source, Step, drive};
use crate::arena::Setup;
use crate::published::Published;
use crate::strategy::Kind;
use serde_json::Value;
use sve_battle_contract::{ReceiptResult, Seat};
use sve_engine::game::player::{SubmissionKind, Viewer};
use sve_engine::policy::{PolicyFailure, Reply, Stop, Strategy};

struct Exhausted;

impl Strategy for Exhausted {
    fn viewer(&self) -> Viewer {
        Viewer::P1
    }

    fn answer(&mut self, _stop: &Stop<'_>) -> Result<Reply, PolicyFailure> {
        Err(PolicyFailure::SearchExhausted)
    }

    fn submitted(&mut self, _reply: &Reply, _result: SubmissionKind) {
        panic!("an exhausted strategy did not submit");
    }
}

#[test]
fn a_missing_answer_diverges_only_when_the_record_has_a_submission() {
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
    let opening = [Step {
        seat: Seat::P1,
        command: None,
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
