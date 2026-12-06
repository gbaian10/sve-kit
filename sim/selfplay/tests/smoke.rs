//! A few fixed seeds on the public card inputs: real cards through the whole wire path.
//!
//! This is a smoke test, not the search. Large runs are a local job; see the crate README.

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

use public_cards::{arena, inputs};
use sve_selfplay::play::{End, Limits, diverged, play};

#[test]
fn fixed_seeds_play_real_cards_without_a_fault_and_replay() {
    let arena = arena(inputs());
    assert!(arena.pools.eligible().len() > 1_000);
    // Past the opening and into the first turns; a debug build takes about 0.1 s a submission.
    let limits = Limits {
        decisions: 30,
        ..Limits::default()
    };
    let stopped = |end: &End| match end {
        End::Finished { .. } => true,
        End::Failed(failure) => failure.kind == "decision_limit",
    };
    let [first, second] = [1, 2].map(|seed| play(&arena, seed, limits));
    for played in [&first, &second] {
        let seed = played.record.seed;
        assert!(stopped(&played.end), "seed {seed}: {:?}", played.end);
        assert!(!played.seen.is_empty(), "seed {seed} showed no card");
    }
    assert_ne!(first.record.setup, second.record.setup);
    // Real cards replay to the same receipts, the same stop and the same board for each seat.
    assert_eq!(diverged(&arena, &first, limits), None);
}
