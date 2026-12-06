//! Native branches at stops reached over the same public fixtures as the whole-match bench.

use crate::fixture::hex;
use crate::matches::{ARENA, FIXTURES};
use crate::measure::Samples;
use crate::note;
use alloc::collections::BTreeSet;
use core::fmt::Write as _;
use core::iter::repeat_with;
use divan::{Bencher, black_box};
use std::env::var_os;
use std::fs::read;
use std::sync::LazyLock;
use sve_battle_contract::{Command, HostMessage, RequestId, Seat, Submit};
use sve_battle_host::{Delivery, LocalSession};
use sve_engine::game::player::observation::ObservedZone;
use sve_engine::game::player::{Hypothesis, SubmissionKind, Viewer};
use sve_engine::policy::{
    Choice, Lookahead, Meter, PolicyFailure, Speculation, Stop, Strategy, Thought, material,
};
use sve_selfplay::arena::Setup;
use sve_selfplay::play::{Limits, Record, Step, Validation, play_setup_with_validation};

const SEED: u64 = 2825;
const BUDGET: u64 = 5_000;
const CANDIDATES: usize = 64;

fn record(pair: &str) -> Record {
    let fixture = &FIXTURES[pair];
    play_setup_with_validation(
        &ARENA,
        fixture.pairing.seed,
        fixture.setup.clone(),
        Limits::default(),
        Validation::Skip,
    )
    .record
}

fn request(index: usize) -> RequestId {
    RequestId::new(format!("r{index}"))
}

fn submit(session: &mut LocalSession, index: usize, step: &Step) {
    let messages = session.submit(
        step.seat,
        &Submit {
            request_id: request(index),
            command: step.command.clone(),
        },
    );
    check_receipt(&messages, index, step);
}

fn check_receipt(messages: &[Delivery], index: usize, step: &Step) {
    assert!(
        messages.iter().any(|out| {
            matches!(&out.message, HostMessage::Receipt(receipt) if receipt.result() == step.result)
        }),
        "prefix receipt differs at {index}"
    );
}

struct AtStop<F> {
    viewer: Viewer,
    command: Command,
    inspect: Option<F>,
}

impl<F> Strategy for AtStop<F>
where
    F: FnOnce(&Stop<'_>),
{
    fn viewer(&self) -> Viewer {
        self.viewer
    }

    fn answer(&mut self, stop: &Stop<'_>) -> Result<Command, PolicyFailure> {
        self.inspect.take().unwrap()(stop);
        Ok(self.command.clone())
    }

    fn submitted(&mut self, _: &Command, _: SubmissionKind) {}
}

fn at_stop<F>(session: &mut LocalSession, index: usize, step: &Step, inspect: F)
where
    F: FnOnce(&Stop<'_>),
{
    let viewer = match step.seat {
        Seat::P1 => Viewer::P1,
        Seat::P2 => Viewer::P2,
    };
    let mut probe = AtStop {
        viewer,
        command: step.command.clone(),
        inspect: Some(inspect),
    };
    let consulted = session
        .consult(step.seat, request(index), &mut probe)
        .unwrap();
    assert!(
        probe.inspect.is_none(),
        "recorded seat was not asked at {index}"
    );
    check_receipt(&consulted.deliveries, index, step);
}

fn hypothesis(setup: &Setup) -> Hypothesis {
    (ARENA.assume.as_ref().unwrap())(&setup.decks).unwrap()
}

fn suppose(stop: &Stop<'_>, assumed: &Hypothesis, meter: &mut Meter) -> Speculation {
    stop.speculate(assumed, SEED, meter).unwrap()
}

fn advance(branch: &mut Speculation, index: usize, meter: &mut Meter) -> (Choice, SubmissionKind) {
    let choice = branch
        .candidates(CANDIDATES)
        .unwrap()
        .choices
        .swap_remove(index);
    let kind = branch.advance(&choice, meter).unwrap();
    (choice, kind)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    name: String,
    pair: String,
    at: usize,
    answers: Vec<usize>,
    #[serde(default)]
    hidden_pair: bool,
    proof: String,
}

static CASES: LazyLock<Vec<Case>> =
    LazyLock::new(|| serde_json::from_str(include_str!("speculation.json")).unwrap());

static INPUT_PIN: LazyLock<()> = LazyLock::new(|| {
    for (key, expected) in [
        (
            "SVE_TEST_SNAPSHOT",
            "4c3e10c653b8849bfce978eba5e71f110805abbfb79acb24863e016d2614de8b",
        ),
        (
            "SVE_TEST_CURRENT_SELECTION",
            "fee688a556ad2ced5e6df77a108c2b59d0902da1e83a5201c977c9b2609b05b7",
        ),
        (
            "SVE_TEST_BATTLE_PROJECTION",
            "f1ad2c5a0998a57e13a104fe2c5a560e1fb2512b731ab96a4b8a73a72dd8f861",
        ),
    ] {
        let actual = hex(&read(var_os(key).unwrap()).unwrap());
        assert_eq!(
            actual, expected,
            "fixed native branch inputs changed: {key}"
        );
    }
    for (bytes, expected) in [
        (
            include_bytes!("../../../../authored/rules/engine/index.yaml").as_slice(),
            "999790bc4a68637578d9e34bbf217b96465f239156837dbc8629f2bf6dabac76",
        ),
        (
            include_bytes!("../../../../authored/rules/keyword-registry.yaml").as_slice(),
            "ce7a7afa881dbff2fc796bcea9dbc6f9b53e12ed1508079345e5ee9f2fd0046e",
        ),
    ] {
        assert_eq!(
            hex(bytes),
            expected,
            "fixed native branch rules or keywords changed"
        );
    }
});

fn names() -> impl Iterator<Item = &'static str> {
    CASES.iter().map(|case| case.name.as_str())
}

fn decision_names() -> impl Iterator<Item = &'static str> {
    let mut seen = BTreeSet::new();
    CASES
        .iter()
        .filter(move |case| seen.insert((case.pair.as_str(), case.at)))
        .map(|case| case.name.as_str())
}

fn before_stop(setup: &Setup, prefix: &[Step]) -> LocalSession {
    let mut session = (ARENA.open)(setup).unwrap();
    session.start();
    for (index, step) in prefix.iter().enumerate() {
        submit(&mut session, index, step);
    }
    session
}

fn think(stop: &Stop<'_>, mut strategy: Lookahead) -> (Command, Thought) {
    let command = strategy.answer(stop).unwrap();
    (command, strategy.thought().unwrap().clone())
}

fn strategy(stop: &Stop<'_>, assumed: &Hypothesis) -> Lookahead {
    Lookahead::new(stop.observation().viewer, Some(assumed.clone()), SEED)
        .limited(BUDGET, CANDIDATES)
}

fn fork(root: &Speculation) -> Speculation {
    root.branch(&mut Meter::new(BUDGET))
}

fn edge(case: &Case, root: &Speculation) -> (Speculation, Choice) {
    let mut branch = fork(root);
    let (last, previous) = case.answers.split_last().unwrap();
    for &answer in previous {
        let (_, result) = advance(&mut branch, answer, &mut Meter::new(BUDGET));
        assert!(
            matches!(
                result,
                SubmissionKind::Applied | SubmissionKind::Cancelled | SubmissionKind::Reverted
            ),
            "fixture rejected a branch prefix answer"
        );
    }
    let choice = branch
        .candidates(CANDIDATES)
        .unwrap()
        .choices
        .swap_remove(*last);
    (branch, choice)
}

#[expect(
    clippy::use_debug,
    reason = "The native benchmark fingerprint includes typed outcomes."
)]
fn proof(case: &Case, prefix: &[Step], stop: &Stop<'_>, assumed: &Hypothesis) -> (String, String) {
    let root = suppose(stop, assumed, &mut Meter::new(BUDGET));
    let mut branch = fork(&root);
    let mut meter = Meter::new(BUDGET);
    let (command, thought) = think(stop, strategy(stop, assumed));
    let mut evidence = format!(
        "{:?}\n{:?}\n{:?}\n{command:?}\n{thought:?}\n{:?}\n{:?}",
        hex(&serde_json::to_vec(prefix).unwrap()),
        stop.wire(),
        stop.observation(),
        root.standing(),
        root.observation(),
    );
    let mut distribution = Vec::new();
    for &answer in &case.answers {
        let before = branch.standing();
        let listed = branch.candidates(CANDIDATES).unwrap();
        let count = listed.choices.len();
        let choice = &listed.choices[answer];
        let kind = branch.advance(choice, &mut meter);
        assert!(
            matches!(
                kind,
                Some(
                    SubmissionKind::Applied | SubmissionKind::Cancelled | SubmissionKind::Reverted
                )
            ),
            "fixture rejected an answer"
        );
        let after = branch.standing();
        write!(
            evidence,
            "\n{before:?}\n{listed:?}\n{answer}\n{kind:?}\n{after:?}\n{:?}",
            branch.observation()
        )
        .unwrap();
        distribution.push(count);
    }
    let digest = hex(evidence.as_bytes());
    let stats = format!(
        "candidates={} case_candidates={distribution:?} steps={} scores={} root_and_branches={} advance_steps=1",
        thought.candidates.len(),
        thought.meter.edges,
        thought.scores.iter().flatten().count(),
        thought.meter.copies,
    );
    (digest, stats)
}

fn hand(session: &LocalSession, viewer: Viewer) -> Vec<String> {
    let seen = session.game().observe(viewer).unwrap();
    let mut cards: Vec<_> = seen
        .players
        .iter()
        .filter(|player| player.player == viewer)
        .flat_map(|player| &player.zones)
        .filter(|zone| zone.kind == ObservedZone::Hand)
        .flat_map(|zone| &zone.cards)
        .map(|entry| entry.card.physical.card.clone())
        .collect();
    cards.sort_unstable();
    cards
}

#[expect(
    clippy::panic,
    reason = "An unknown operation invalidates a benchmark run."
)]
pub(super) fn measure(operation: &str, name: &str, samples: Samples<'_, '_>) {
    LazyLock::force(&INPUT_PIN);
    let case = CASES.iter().find(|case| case.name == name).unwrap();
    let record = record(&case.pair);
    let (setup, prefix) = (&record.setup, &record.steps[..case.at]);
    let assumed = hypothesis(setup);
    let step = &record.steps[case.at];
    let mut session = before_stop(setup, prefix);
    let mut equivalent = setup.clone();
    let opponent = case.hidden_pair.then(|| {
        let (opponent, seat) = match step.seat {
            Seat::P1 => (Viewer::P2, 1),
            Seat::P2 => (Viewer::P1, 0),
        };
        equivalent.decks[seat].main.reverse();
        opponent
    });
    let repeat_assumed = hypothesis(&equivalent);
    let mut repeat = before_stop(&equivalent, prefix);
    if let Some(viewer) = opponent {
        assert!(
            hand(&session, viewer) != hand(&repeat, viewer),
            "fixture must change the other seat's hidden hand"
        );
    }
    let mut expected = None;
    at_stop(&mut repeat, case.at, step, |stop| {
        expected = Some(proof(case, prefix, stop, &repeat_assumed));
    });
    at_stop(&mut session, case.at, step, |stop| {
        let (digest, stats) = proof(case, prefix, stop, &assumed);
        assert!(
            expected.as_ref() == Some(&(digest.clone(), stats.clone())),
            "{name} did not reproduce"
        );
        assert_eq!(
            case.proof, digest,
            "{name} changed pinned branch input or result"
        );
        note(format!("speculation {name}: proof={digest} {stats}"));
        let ready = suppose(stop, &assumed, &mut Meter::new(BUDGET));
        match operation {
            "root" => samples.run(
                || Meter::new(BUDGET),
                |mut meter| suppose(stop, &assumed, &mut meter),
            ),
            "fork_drop" | "fork_drop_siblings" => {
                let retained: usize = if operation == "fork_drop_siblings" {
                    3
                } else {
                    0
                };
                let (parent, _) = edge(case, &ready);
                let siblings: Vec<_> = repeat_with(|| fork(&parent)).take(retained).collect();
                samples.run(|| (), |()| drop(black_box(fork(&parent))));
                drop(black_box(siblings));
                note(format!("fork_drop {name}: retained_siblings={retained}"));
            }
            "advance_native" => samples.run(
                || {
                    let (branch, choice) = edge(case, &ready);
                    (branch, choice, Meter::new(BUDGET))
                },
                |(mut branch, choice, mut meter)| {
                    let result = branch.advance(&choice, &mut meter);
                    (branch, choice, meter, result)
                },
            ),
            "score" => {
                let (mut branch, choice) = edge(case, &ready);
                branch.advance(&choice, &mut Meter::new(BUDGET)).unwrap();
                samples.run(|| (), |()| branch.observation().as_ref().map(material));
            }
            "decision" => samples.run(
                || strategy(stop, &assumed),
                |mut strategy| {
                    let command = strategy.answer(stop);
                    (strategy, command)
                },
            ),
            _ => panic!("unknown speculation operation {operation}"),
        }
    });
}

#[divan::bench(args = names(), sample_count = 10, sample_size = 1)]
fn advance_native(bencher: Bencher<'_, '_>, name: &str) {
    measure("advance_native", name, Samples::Divan(bencher));
}

#[divan::bench(args = names(), sample_count = 10, sample_size = 1)]
fn fork_drop(bencher: Bencher<'_, '_>, name: &str) {
    measure("fork_drop", name, Samples::Divan(bencher));
}

#[divan::bench(args = names(), sample_count = 10, sample_size = 1)]
fn fork_drop_siblings(bencher: Bencher<'_, '_>, name: &str) {
    measure("fork_drop_siblings", name, Samples::Divan(bencher));
}

#[divan::bench(args = names(), sample_count = 10, sample_size = 1)]
fn root(bencher: Bencher<'_, '_>, name: &str) {
    measure("root", name, Samples::Divan(bencher));
}

#[divan::bench(args = names(), sample_count = 10, sample_size = 1)]
fn score(bencher: Bencher<'_, '_>, name: &str) {
    measure("score", name, Samples::Divan(bencher));
}

#[divan::bench(args = decision_names(), sample_count = 10, sample_size = 1)]
fn decision(bencher: Bencher<'_, '_>, name: &str) {
    measure("decision", name, Samples::Divan(bencher));
}
