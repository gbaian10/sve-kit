//! The first edges of the representative set as one Divan benchmark. A simulated CPU counts
//! a benchmark once and runs about 50 times slower, so the whole set is out of reach there.

use super::{Fixture, Set, Site, StopKind, advanced, decks, prefixes, stop, walk};
use alloc::collections::VecDeque;
use divan::Bencher;
use sve_engine::policy::{Choice, Meter, Speculation, THINK_EDGES};

/// Leading edges of `representative.jsonl`: the 32 of match 0 and the first 32 of match 1.
const STEPS: usize = 64;

type Captured = (Speculation, Choice, super::Outcome);

/// Each edge advances a copy taken just before the AI advanced its own branch. The copy shares
/// the branch's game, so it copies each shared part it writes, even one the branch already
/// owned after its earlier advances: later edges of a branch count more copying. The AI's own
/// advance comes first and fills the caches the copy reads, and a copy takes the public
/// `advance`, so a deferred main action reads the question the branch has already built.
#[divan::bench(sample_count = 10, sample_size = 1)]
fn representative_steps(bencher: Bencher<'_, '_>) {
    let pool = decks::load();
    let fixture = Fixture::parse(&Set::Representative.fixture());
    fixture.check_size(Set::Representative);
    let pinned = &fixture.steps[..STEPS];
    let sites: VecDeque<Site> = pinned.iter().map(|(site, _, _)| *site).collect();
    let games = prefixes(&fixture.header.games, sites.iter().copied());
    let (pending, captured) = walk(
        Set::Representative,
        games,
        &pool,
        (sites, Vec::<(Captured, StopKind, String)>::new()),
        |(pending, captured), site, branch, choice, advance| {
            if pending.front() != Some(&site) {
                return advance(branch);
            }
            pending.pop_front().unwrap();
            let question = branch.bench_question().unwrap();
            let copy = branch.branch(&mut Meter::new(THINK_EDGES));
            let result = advance(branch);
            assert!(advanced(result), "sample {site:?} did not advance");
            captured.push((
                (copy, choice.clone(), result),
                StopKind::from(question.purpose),
                stop(question.shape),
            ));
            result
        },
    );
    assert!(pending.is_empty(), "some sampled sites were not replayed");
    let captured: Vec<_> = captured
        .into_iter()
        .zip(pinned)
        .map(|((edge, kind, shape), (site, pinned_kind, pinned_shape))| {
            assert!(
                kind == *pinned_kind && shape == *pinned_shape,
                "sample {site:?} reached another question"
            );
            edge
        })
        .collect();
    let copies = || {
        captured
            .iter()
            .map(|(copy, choice, _)| {
                let mut meter = Meter::new(THINK_EDGES);
                (copy.branch(&mut meter), choice, meter)
            })
            .collect::<Vec<_>>()
    };
    bencher.with_inputs(copies).bench_local_values(|edges| {
        edges
            .into_iter()
            .map(|(mut branch, choice, mut meter)| {
                let result = branch.advance(choice, &mut meter);
                (branch, result)
            })
            .collect::<Vec<_>>()
    });
    // Checked after timing: a simulated run times only once, so a check first would warm it.
    for ((mut branch, choice, mut meter), (_, _, result)) in copies().into_iter().zip(&captured) {
        assert!(
            branch.advance(choice, &mut meter) == *result,
            "a copied branch advanced otherwise"
        );
    }
}
