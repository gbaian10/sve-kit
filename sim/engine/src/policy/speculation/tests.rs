use super::{Meter, SubmissionKind};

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
