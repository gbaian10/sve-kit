use super::{Meter, Speculation, Standing, SubmissionKind, Viewer};
use crate::game::Game;
use alloc::sync::Arc;
use serde_json::{Value, json};

#[test]
fn a_fault_spends_one_decision_and_closes_only_its_branch() {
    let position = json!({
        "history":"explicit",
        "turn":{"active":"P1","first_player":"P1","phase":"main","elapsed_turns":{"P1":1_u8,"P2":0_u8}},
        "players":{"P1":{"leader":{"life":20_u8}},"P2":{"leader":{"life":20_u8}}},
        "semantic_state":{"turn_schedule":{"current":u64::MAX}}
    });
    let game = Game::new(
        Arc::default(),
        &position,
        &Value::Null,
        &Value::Null,
        "budget",
    )
    .unwrap();
    let root = Speculation::new(game, Viewer::P1);
    let end = root.candidates(1).unwrap().choices.pop().unwrap();
    let mut meter = Meter::new(3);
    let mut branch = root.branch(&mut meter);
    assert_eq!(
        branch.advance(&end, &mut meter),
        Some(SubmissionKind::Applied)
    );
    let pass = branch.candidates(1).unwrap().choices.pop().unwrap();
    assert_eq!(
        branch.advance(&pass, &mut meter),
        Some(SubmissionKind::EngineFault)
    );
    assert_eq!(
        (meter.edges, meter.faults, meter.rejected, meter.left()),
        (1, 1, 0, 1)
    );
    assert_eq!(branch.standing(), Standing::Fault);
    assert_eq!(branch.advance(&end, &mut meter), None);
    assert!(!root.step(&end, &mut meter).unwrap().settled);
    assert_eq!((meter.edges, meter.faults, meter.left()), (2, 1, 0));
}

/// A fault is charged like a decision whether or not the rules had begun to carry the answer
/// out; a refusal is charged nothing.
#[test]
fn every_answer_but_a_refusal_spends_the_budget() {
    let mut meter = Meter::new(5);
    for kind in [
        SubmissionKind::Applied,
        SubmissionKind::Cancelled,
        SubmissionKind::Reverted,
        SubmissionKind::Rejected,
        SubmissionKind::EngineFault,
    ] {
        meter.charge(kind);
    }
    assert_eq!((meter.edges, meter.rejected, meter.faults), (3, 1, 1));
    assert_eq!(meter.left(), 1);
    meter.charge(SubmissionKind::EngineFault);
    meter.charge(SubmissionKind::EngineFault);
    assert_eq!(meter.left(), 0, "the budget never goes below nothing");
}
