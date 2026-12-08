//! Whole thinks at a few points of the thinking set as Divan benchmarks, for a simulated CPU
//! that counts each benchmark once and cannot replay the whole set in time.

use super::super::super::measure::Samples;
use super::{
    Measure, Replaying, Tag, answered, at, checked, consult, decks, fresh, next, open_match, proof,
    think_seed,
};
use divan::Bencher;
use sve_battle_contract::{Command, Seat};
use sve_engine::game::player::{Hypothesis, SubmissionKind, Viewer};
use sve_engine::policy::{PolicyFailure, Stop, Strategy};

/// Each benchmark thinks at the first point that carries its tag: early, mid-game, late and on
/// the second match.
const TAGS: [&str; 4] = ["payment", "turns_3_4", "quick", "evolution"];

/// Replays a seat's recorded answers, but first times a fresh seat's think on the point's stop.
struct AtPoint<'run, 'bench, 'options> {
    replaying: &'run mut dyn Strategy,
    timed: Option<Timed<'run, 'bench, 'options>>,
}

struct Timed<'run, 'bench, 'options> {
    bencher: Bencher<'bench, 'options>,
    hypothesis: &'run Hypothesis,
    point: (usize, usize, Seat),
    inputs: &'run str,
    proof: &'run str,
}

impl Timed<'_, '_, '_> {
    fn run(self, stop: &Stop<'_>) {
        let (game, submission, _) = self.point;
        let seed = think_seed(game, submission);
        // Timed before the proof, as in time mode: a think fills caches of the stop's game, and
        // a simulated run times only its first think. That first think is the one proved.
        let mut first = None;
        Samples::Divan(self.bencher).run(
            || fresh(stop, self.hypothesis, seed),
            |mut seat| {
                let answer = seat.answer(stop);
                // The seat and its thought are released after timing, as in time mode.
                if first.is_none() {
                    first = Some((seat, answer));
                    None
                } else {
                    Some((seat, answer))
                }
            },
        );
        let (seat, answer) = first.unwrap();
        assert_eq!(
            proof(self.inputs, self.point, stop, &answered(answer, &seat)),
            self.proof,
            "the think at {game}:{submission} no longer matches its proof"
        );
    }
}

impl Strategy for AtPoint<'_, '_, '_> {
    fn viewer(&self) -> Viewer {
        self.replaying.viewer()
    }

    fn answer(&mut self, stop: &Stop<'_>) -> Result<Command, PolicyFailure> {
        if let Some(timed) = self.timed.take() {
            timed.run(stop);
        }
        self.replaying.answer(stop)
    }

    fn submitted(&mut self, command: &Command, result: SubmissionKind) {
        self.replaying.submitted(command, result);
    }
}

fn tags() -> impl Iterator<Item = &'static str> {
    TAGS.into_iter()
}

#[divan::bench(args = tags(), sample_count = 10, sample_size = 1)]
fn lookahead_think(bencher: Bencher<'_, '_>, tag: &str) {
    let pool = decks::load();
    let fixture = checked(&pool);
    let wanted = Tag::ALL
        .into_iter()
        .find(|known| known.name() == tag)
        .unwrap();
    let ((game, point, seat), pinned) = fixture
        .points
        .iter()
        .filter(|point| point.3.contains(&wanted))
        .map(|point| ((point.0, point.1, point.2), point.4.as_str()))
        .next()
        .unwrap();
    let played = &fixture.header.games[game];
    let (mut session, hypothesis) = open_match(played.spec(), &pool);
    let mut players = [Viewer::P1, Viewer::P2]
        .map(|viewer| Replaying::new(viewer, &played.answers[usize::from(viewer == Viewer::P2)]));
    for submission in 0..point {
        let asked = next(&session).ok().unwrap();
        consult(&mut session, submission, asked, &mut players[at(asked)]);
    }
    assert_eq!(
        next(&session).ok(),
        Some(seat),
        "the point is the other seat's"
    );
    let mut timing = AtPoint {
        replaying: &mut players[at(seat)],
        timed: Some(Timed {
            bencher,
            hypothesis: &hypothesis,
            point: (game, point, seat),
            inputs: fixture.inputs(Measure::Lookahead),
            proof: pinned,
        }),
    };
    consult(&mut session, point, seat, &mut timing);
    assert!(timing.timed.is_none(), "the point's seat was not asked");
}
