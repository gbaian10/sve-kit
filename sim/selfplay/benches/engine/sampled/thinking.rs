//! The thinking set: decision points from the representative schedule's lookahead matches, where
//! a fresh one-step seat thinks once each, and part of which are also expanded deep (see
//! [`expand`]). No position is stored. The fixture keeps each seat's main-action answers as
//! candidate positions; every other answer is the default policy's, as it was in the match. A
//! replay reaches each point, where the measurement is timed on the stop the host has just
//! built, before the replay answers it.

mod expand;

use super::super::INPUTS;
use super::super::fixture::hex;
use super::super::measure::{Mode, Samples, cpu_ns, trace, work};
use super::report::{counts, medians, summary};
use super::{MATCH_SEED, MatchSpec, SUBMISSIONS, Set, advanced, decks, open_match, schedule};
use alloc::collections::{BTreeMap, BTreeSet, VecDeque};
use alloc::rc::Rc;
use alloc::vec::IntoIter;
use core::cell::RefCell;
use core::fmt::Write as _;
use divan::{Bencher, black_box};
use rand::SeedableRng as _;
use rand::seq::SliceRandom as _;
use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::env::{var, var_os};
use std::fs;
use std::io::{Write as _, stderr, stdout};
use std::path::{Path, PathBuf};
use std::time::Instant;
use sve_battle_contract::{Command, RequestId, Seat};
use sve_battle_host::{Consulted, LocalSession};
use sve_engine::game::player::observation::Observation;
use sve_engine::game::player::{
    DecisionShape, DiscardKind, EvolutionQuestion, Hypothesis, Input, QuestionShape,
    SpeculationError, SubmissionKind, Viewer,
};
use sve_engine::policy::{
    BasicPolicy, Choice, Lookahead, Meter, PolicyFailure, Standing, Stop, Strategy,
    THINK_CANDIDATES, THINK_EDGES, Thought, bench_steps, candidates,
};
use sve_selfplay::baseline::{peak_kib, restart_peak};
use sve_selfplay::strategy::drawn;

/// Decision points in the set.
const POINTS: usize = 1_000;
/// Orders the eligible points before the floors and the rest are drawn.
const SAMPLE_SEED: u64 = 2_861;
/// Names a point's think stream, together with the point's coordinates.
const THINK_STREAM: &str = "sve-bench thinking";
/// One character per candidate position, in the shared candidate order.
const CODES: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz-_";
/// The recorded answer was the default policy's.
const DEFAULT: u8 = b'.';
/// The fewest points each tag must hold. Pinned from the first census: a later generation that
/// falls short fails rather than lowering a floor.
const FLOORS: [(Tag, usize); 10] = [
    (Tag::Turns1To2, 60),
    (Tag::Turns3To4, 60),
    (Tag::Turns5To6, 60),
    (Tag::Turns7Up, 60),
    (Tag::Payment, 60),
    (Tag::Target, 60),
    (Tag::Trigger, 60),
    (Tag::Quick, 60),
    (Tag::Evolution, 60),
    (Tag::Terminal, 30),
];

/// How the thinking set's points are drawn from the decision points.
const THINKING: Draw = Draw {
    name: "thinking",
    seed: SAMPLE_SEED,
    floors: &FLOORS,
    points: POINTS,
};

const _: () = assert!(
    CODES.len() >= THINK_CANDIDATES,
    "a candidate position has no code"
);

/// How points are drawn: each floor first, a tag's points taken a match at a time, then the
/// rest at random.
pub(super) struct Draw {
    /// Names the draw in census lines and errors.
    name: &'static str,
    seed: u64,
    floors: &'static [(Tag, usize)],
    points: usize,
}

/// What a timed process runs at each of its points. A process runs one: the two read the game
/// in different orders and would warm each other's caches.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Measure {
    /// A fresh one-step `lookahead` think, at every point.
    Lookahead,
    /// The deep-chain expansion, at the points drawn for it.
    Expand,
}

impl Measure {
    const fn name(self) -> &'static str {
        match self {
            Self::Lookahead => "lookahead",
            Self::Expand => "expand",
        }
    }
}

/// What a decision point's think goes through. A point is in exactly one turn band; the other
/// tags come from the questions its seat answered in the think's branches.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub(super) enum Tag {
    #[serde(rename = "turns_1_2")]
    Turns1To2,
    #[serde(rename = "turns_3_4")]
    Turns3To4,
    #[serde(rename = "turns_5_6")]
    Turns5To6,
    #[serde(rename = "turns_7_up")]
    Turns7Up,
    /// A cost, its materials or route, or a normal evolution's payment.
    #[serde(rename = "payment")]
    Payment,
    #[serde(rename = "target")]
    Target,
    /// Pending occurrences or a trigger quota.
    #[serde(rename = "trigger")]
    Trigger,
    /// A Quick window that offered a play besides Pass.
    #[serde(rename = "quick")]
    Quick,
    #[serde(rename = "evolution")]
    Evolution,
    /// A branch reached the end of the game.
    #[serde(rename = "terminal")]
    Terminal,
    /// The think valued no answer and gave the default one.
    #[serde(rename = "fallback")]
    Fallback,
}

impl Tag {
    const ALL: [Self; 11] = [
        Self::Turns1To2,
        Self::Turns3To4,
        Self::Turns5To6,
        Self::Turns7Up,
        Self::Payment,
        Self::Target,
        Self::Trigger,
        Self::Quick,
        Self::Evolution,
        Self::Terminal,
        Self::Fallback,
    ];

    fn name(self) -> String {
        serde_json::to_value(self)
            .unwrap()
            .as_str()
            .unwrap()
            .to_owned()
    }
}

/// How a scheduled match ended.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum End {
    P1,
    P2,
    Draw,
    /// The submission limit came first.
    Limit,
}

/// One scheduled match and every main-action answer its seats gave.
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Played {
    decks: [usize; 2],
    seed: u64,
    chooser: Seat,
    end: End,
    /// One character per decision point, in seat order: a position in the shared candidate
    /// order, or `.` for the default answer.
    answers: [String; 2],
}

impl Played {
    const fn spec(&self) -> MatchSpec {
        MatchSpec {
            decks: self.decks,
            seed: self.seed,
            chooser: self.chooser,
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Header {
    /// Hash of every other byte of the file.
    proof: String,
    /// Hash of the inputs, the schedule's seeds, the think's limits and the floors.
    inputs: String,
    /// Hash of `inputs`, the expansion's budget and the draw of its points.
    expand_inputs: String,
    games: Vec<Played>,
}

/// Match, submission, seat, tags, the lookahead proof and, for a point that is also expanded,
/// the expansion proof of one decision point.
pub(super) type Point = (usize, usize, Seat, Vec<Tag>, String, Option<String>);

pub(super) struct Fixture {
    header: Header,
    points: Vec<Point>,
}

impl Fixture {
    fn path() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("benches/engine/sampled/thinking.jsonl")
    }

    fn parse(text: &str) -> Self {
        let mut lines = text.lines();
        Self {
            header: serde_json::from_str(lines.next().unwrap()).unwrap(),
            points: lines
                .map(|line| serde_json::from_str(line).unwrap())
                .collect(),
        }
    }

    fn jsonl(&self) -> String {
        let mut text = serde_json::to_string(&self.header).unwrap();
        text.push('\n');
        for point in &self.points {
            writeln!(text, "{}", serde_json::to_string(point).unwrap()).unwrap();
        }
        text
    }

    fn proof(&self) -> String {
        let unproved = Self {
            header: Header {
                proof: String::new(),
                ..self.header.clone()
            },
            points: self.points.clone(),
        };
        hex(unproved.jsonl().as_bytes())
    }

    /// The points `measure` runs at, in file order, with the proofs they are pinned to.
    fn pinned(&self, measure: Measure) -> impl Iterator<Item = ((usize, usize, Seat), &str)> {
        self.points.iter().filter_map(move |point| {
            let proof = match measure {
                Measure::Lookahead => Some(point.4.as_str()),
                Measure::Expand => point.5.as_deref(),
            };
            proof.map(|proof| ((point.0, point.1, point.2), proof))
        })
    }

    fn by_game(&self, measure: Measure) -> BTreeMap<usize, Vec<(usize, Seat)>> {
        let mut games = BTreeMap::<_, Vec<_>>::new();
        for ((game, submission, seat), _) in self.pinned(measure) {
            games.entry(game).or_default().push((submission, seat));
        }
        games
    }

    /// What `measure`'s proofs are pinned to.
    fn inputs(&self, measure: Measure) -> &str {
        match measure {
            Measure::Lookahead => &self.header.inputs,
            Measure::Expand => &self.header.expand_inputs,
        }
    }
}

/// What a fresh one-step seat makes of a stop: its answer, its think and why it could not think.
type Answered = (
    Result<Command, PolicyFailure>,
    Option<Thought>,
    Option<SpeculationError>,
);

/// The think stream of the point at `game`'s `submission`.
pub(super) fn think_seed(game: usize, submission: usize) -> u64 {
    Sha256::digest(format!("{THINK_STREAM} {game} {submission}"))
        .iter()
        .take(8)
        .fold(0, |seed, byte| (seed << 8_u8) | u64::from(*byte))
}

fn fresh(stop: &Stop<'_>, hypothesis: &Hypothesis, seed: u64) -> Lookahead {
    Lookahead::new(stop.observation().viewer, Some(hypothesis.clone()), seed)
}

fn answered(answer: Result<Command, PolicyFailure>, seat: &Lookahead) -> Answered {
    (answer, seat.thought().cloned(), seat.refused().cloned())
}

fn think(stop: &Stop<'_>, hypothesis: &Hypothesis, seed: u64) -> Answered {
    let mut seat = fresh(stop, hypothesis, seed);
    let answer = seat.answer(stop);
    answered(answer, &seat)
}

fn proof(
    inputs: &str,
    point: (usize, usize, Seat),
    stop: &Stop<'_>,
    answered: &Answered,
) -> String {
    let (game, submission, seat) = point;
    let evidence = format!(
        "lookahead\n{inputs}\n{game} {submission} {seat:?}\n{:?}\n{:?}\n{answered:?}",
        stop.observation(),
        stop.question()
    );
    // 64 bits name a drift at a fixed coordinate; the header proof covers the whole file.
    let mut proof = hex(evidence.as_bytes());
    proof.truncate(16);
    proof
}

#[expect(
    clippy::use_debug,
    reason = "The floors are part of what a set is pinned to."
)]
fn inputs(pool: &[decks::PooledDeck]) -> String {
    let mut text = String::new();
    for part in [
        INPUTS.snapshot.as_bytes(),
        &serde_json::to_vec(&INPUTS.selection).unwrap(),
        INPUTS.rules.as_bytes(),
        INPUTS.keywords.as_bytes(),
    ] {
        writeln!(text, "{}", hex(part)).unwrap();
    }
    for entry in pool {
        let deck = serde_json::to_string(&entry.deck).unwrap();
        writeln!(text, "{} {} {deck}", entry.index, entry.weight).unwrap();
    }
    writeln!(
        text,
        "{MATCH_SEED} {SUBMISSIONS} {SAMPLE_SEED} {THINK_STREAM} {THINK_EDGES} {THINK_CANDIDATES} {POINTS} {FLOORS:?}"
    )
    .unwrap();
    hex(text.as_bytes())
}

fn band(seen: &Observation) -> Tag {
    match seen.turn.elapsed_turns.iter().copied().max().unwrap_or(0) {
        0..=2 => Tag::Turns1To2,
        3..=4 => Tag::Turns3To4,
        5..=6 => Tag::Turns5To6,
        _ => Tag::Turns7Up,
    }
}

const fn paid(decision: &DecisionShape) -> bool {
    matches!(
        decision,
        DecisionShape::ResourceEntryPayment { .. }
            | DecisionShape::OptionalCost
            | DecisionShape::ResolutionPayment
            | DecisionShape::CostMaterials(_)
            | DecisionShape::ExchangeRoutes(_)
            | DecisionShape::Discard {
                kind: DiscardKind::Cost,
                ..
            }
    )
}

/// What answering a question of `shape` tags a point with.
const fn shape_tags(shape: &QuestionShape) -> &'static [Tag] {
    match shape {
        QuestionShape::Evolution(EvolutionQuestion::Payment(_)) => &[Tag::Evolution, Tag::Payment],
        QuestionShape::Evolution(_) => &[Tag::Evolution],
        QuestionShape::Decision(decision) if paid(decision) => &[Tag::Payment],
        QuestionShape::Decision(DecisionShape::Targets(_)) => &[Tag::Target],
        QuestionShape::Decision(DecisionShape::Pending(_) | DecisionShape::TriggerQuota(_)) => {
            &[Tag::Trigger]
        }
        QuestionShape::Decision(DecisionShape::Quick { options, .. }) if !options.is_empty() => {
            &[Tag::Quick]
        }
        QuestionShape::Decision(_)
        | QuestionShape::Opening(_)
        | QuestionShape::Closing(_)
        | QuestionShape::ActionWindow(_) => &[],
    }
}

/// A point's tags: its turn band, what its seat answered in the think's branches, whether a
/// branch ended the game, and whether the think fell back to the default answer. Only answers
/// the rules took count.
fn classify(stop: &Stop<'_>, hypothesis: &Hypothesis, seed: u64) -> BTreeSet<Tag> {
    let viewer = stop.observation().viewer;
    let tags = Rc::new(RefCell::new(BTreeSet::from([band(stop.observation())])));
    let capture = Rc::clone(&tags);
    let watched = bench_steps::observe(
        Box::new(move |branch, _, advance| {
            // Read on copies: building a branch's own question would change how it advances.
            let asked = branch.branch(&mut Meter::new(0)).bench_question();
            let result = advance(branch);
            if advanced(result) {
                let mut collected = capture.borrow_mut();
                if let Some(question) = asked.filter(|question| question.actor == viewer) {
                    collected.extend(shape_tags(&question.shape));
                }
                let ended = branch.branch(&mut Meter::new(0)).standing();
                if matches!(ended, Standing::Finished { .. }) {
                    collected.insert(Tag::Terminal);
                }
            }
            result
        }),
        || think(stop, hypothesis, seed),
    );
    assert!(
        watched == think(stop, hypothesis, seed),
        "classifying a think changed what it found"
    );
    let mut tags = Rc::into_inner(tags).unwrap().into_inner();
    if !watched
        .1
        .is_some_and(|thought| thought.scores.iter().any(Option::is_some))
    {
        tags.insert(Tag::Fallback);
    }
    tags
}

const fn at(seat: Seat) -> usize {
    match seat {
        Seat::P1 => 0,
        Seat::P2 => 1,
    }
}

pub(super) const fn seat_name(seat: Seat) -> &'static str {
    match seat {
        Seat::P1 => "P1",
        Seat::P2 => "P2",
    }
}

/// The seat asked next, or how the match ended.
#[expect(
    clippy::panic,
    clippy::panic_in_result_fn,
    reason = "An engine fault invalidates the fixture even when reproduced."
)]
fn next(session: &LocalSession) -> Result<Seat, End> {
    match session.game().input(Viewer::P1) {
        Input::Question(_) => Ok(Seat::P1),
        Input::Waiting(_) => Ok(Seat::P2),
        Input::Finished {
            winner: Some(Viewer::P1),
        } => Err(End::P1),
        Input::Finished {
            winner: Some(Viewer::P2),
        } => Err(End::P2),
        Input::Finished { winner: None } => Err(End::Draw),
        Input::EngineFault => panic!("thinking match reached an engine fault"),
    }
}

/// How a match stopped after its last submission.
fn ended(session: &LocalSession) -> End {
    next(session).err().unwrap_or(End::Limit)
}

fn consult(
    session: &mut LocalSession,
    submission: usize,
    seat: Seat,
    player: &mut dyn Strategy,
) -> Consulted {
    let request = RequestId::new(format!("r{submission}"));
    let consulted = session.consult(seat, request, player).unwrap();
    assert!(
        consulted.sent.is_some() && session.stopped().is_none(),
        "no continuation at submission {submission}"
    );
    consulted
}

fn hashed(consulted: &Consulted) -> [u8; 32] {
    Sha256::digest(serde_json::to_vec(consulted).unwrap()).into()
}

/// A decision point of a driven match, before sampling.
pub(super) struct Eligible {
    game: usize,
    submission: usize,
    seat: Seat,
    tags: BTreeSet<Tag>,
}

/// The seat that drove a scheduled match: it classifies each of its decision points, answers as
/// the representative set's lookahead seat and keeps the position of each answer.
struct Driving {
    driver: Lookahead,
    hypothesis: Hypothesis,
    game: usize,
    submission: usize,
    answers: String,
    points: Vec<(usize, BTreeSet<Tag>)>,
}

impl Strategy for Driving {
    fn viewer(&self) -> Viewer {
        self.driver.viewer()
    }

    fn answer(&mut self, stop: &Stop<'_>) -> Result<Command, PolicyFailure> {
        let main = matches!(stop.question(), QuestionShape::ActionWindow(_));
        if main {
            let seed = think_seed(self.game, self.submission);
            let tags = classify(stop, &self.hypothesis, seed);
            self.points.push((self.submission, tags));
        }
        let command = self.driver.answer(stop)?;
        if main {
            let chosen = self.driver.thought().and_then(|thought| thought.chosen);
            self.answers.push(char::from(
                chosen.map_or(DEFAULT, |position| CODES[position]),
            ));
        }
        Ok(command)
    }

    fn submitted(&mut self, command: &Command, result: SubmissionKind) {
        self.driver.submitted(command, result);
    }
}

/// Plays a scheduled match with lookahead seats, as the representative set does, and returns
/// it with its decision points and a hash of each consultation.
fn drive(
    game: usize,
    spec: MatchSpec,
    pool: &[decks::PooledDeck],
) -> (Played, Vec<Eligible>, Vec<[u8; 32]>) {
    let (mut session, hypothesis) = open_match(spec, pool);
    // Each seat's stream, as `Kind::seat_assuming` gives a lookahead seat.
    let mut players = [
        (Viewer::P1, drawn(spec.seed)),
        (Viewer::P2, !drawn(spec.seed)),
    ]
    .map(|(viewer, stream)| Driving {
        driver: Lookahead::new(viewer, Some(hypothesis.clone()), stream),
        hypothesis: hypothesis.clone(),
        game,
        submission: 0,
        answers: String::new(),
        points: Vec::new(),
    });
    let mut trail = Vec::new();
    for submission in 0..SUBMISSIONS {
        let Ok(seat) = next(&session) else {
            break;
        };
        let player = &mut players[at(seat)];
        player.submission = submission;
        trail.push(hashed(&consult(&mut session, submission, seat, player)));
    }
    let end = ended(&session);
    let mut eligible = Vec::new();
    for (seat, player) in [Seat::P1, Seat::P2].into_iter().zip(&mut players) {
        eligible.extend(player.points.drain(..).map(|(submission, tags)| Eligible {
            game,
            submission,
            seat,
            tags,
        }));
    }
    let [first, second] = players.map(|player| player.answers);
    let played = Played {
        decks: spec.decks,
        seed: spec.seed,
        chooser: spec.chooser,
        end,
        answers: [first, second],
    };
    (played, eligible, trail)
}

/// What a measurement found at a point, besides its time and proof.
#[derive(PartialEq)]
pub(super) enum Outcome {
    Thought(Answered),
    Expanded(expand::Summary),
}

/// What a measurement at a point gave: its CPU time in time mode, what it found and its proof.
pub(super) struct Measured {
    cpu: Option<u64>,
    outcome: Outcome,
    proof: String,
}

/// A measurement to run on the next stop, which must be the point's.
#[derive(Clone, Copy)]
pub(super) struct Probe<'run> {
    point: (usize, usize, Seat),
    measure: Measure,
    mode: Mode,
    hypothesis: &'run Hypothesis,
    /// What the measurement's proofs are pinned to.
    inputs: &'run str,
}

impl Probe<'_> {
    fn run(self, stop: &Stop<'_>) -> Measured {
        match self.measure {
            Measure::Lookahead => self.think(stop),
            Measure::Expand => expand::run(self, stop),
        }
    }

    /// Times a fresh seat's answer, then takes the proof while the stop is still the host's.
    fn think(self, stop: &Stop<'_>) -> Measured {
        let (game, submission, _) = self.point;
        let mut seat = fresh(stop, self.hypothesis, think_seed(game, submission));
        let mut cpu = None;
        let answer = match self.mode {
            Mode::Time => {
                let start = cpu_ns();
                let answer = black_box(seat.answer(stop));
                cpu = Some(cpu_ns().saturating_sub(start));
                answer
            }
            Mode::Trace => trace(|| seat.answer(stop)),
            Mode::Work => work(&format!("thinking:{game}:{submission}"), || {
                seat.answer(stop)
            }),
        };
        let answered = answered(answer, &seat);
        let proof = proof(self.inputs, self.point, stop, &answered);
        Measured {
            cpu,
            outcome: Outcome::Thought(answered),
            proof,
        }
    }
}

/// Gives a seat's recorded answers again: the recorded candidate at each decision point, the
/// default answer everywhere else, with the default policy told every result as the recording
/// seat's fallback was. At a sampled point it first runs the probe on the stop.
struct Replaying<'run> {
    fallback: BasicPolicy,
    answers: IntoIter<u8>,
    stated: Option<Choice>,
    probe: Option<Probe<'run>>,
    measured: Option<Measured>,
}

impl Replaying<'_> {
    fn new(viewer: Viewer, answers: &str) -> Self {
        Self {
            fallback: BasicPolicy::new(viewer),
            answers: answers.as_bytes().to_vec().into_iter(),
            stated: None,
            probe: None,
            measured: None,
        }
    }
}

/// The candidate `code` records, or `default` for the default answer.
#[expect(
    clippy::panic_in_result_fn,
    reason = "A record the replay cannot follow invalidates the run."
)]
fn recorded(
    code: Option<u8>,
    question: &QuestionShape,
    default: Choice,
) -> Result<Choice, PolicyFailure> {
    assert!(code.is_some(), "a decision point has no recorded answer");
    let code = code.unwrap();
    if code == DEFAULT {
        return Ok(default);
    }
    let position = CODES.iter().position(|known| *known == code);
    assert!(
        position.is_some(),
        "invalid recorded answer {}",
        char::from(code)
    );
    let position = position.unwrap();
    let mut listed = candidates(question, THINK_CANDIDATES)?;
    assert!(
        position < listed.choices.len(),
        "recorded answer {position} is not among {} candidates",
        listed.choices.len()
    );
    Ok(listed.choices.swap_remove(position))
}

impl Strategy for Replaying<'_> {
    fn viewer(&self) -> Viewer {
        self.fallback.viewer()
    }

    #[expect(
        clippy::panic_in_result_fn,
        reason = "A sampled point that is not a decision point invalidates the run."
    )]
    fn answer(&mut self, stop: &Stop<'_>) -> Result<Command, PolicyFailure> {
        let main = matches!(stop.question(), QuestionShape::ActionWindow(_));
        if let Some(probe) = self.probe.take() {
            assert!(main, "a sampled stop is not a decision point");
            self.measured = Some(probe.run(stop));
        }
        // As the recording seat did, the default policy hears every question.
        let mut choice = self.fallback.choose(stop.observation(), stop.question())?;
        if main {
            choice = recorded(self.answers.next(), stop.question(), choice)?;
        }
        let command = stop
            .command(&choice)
            .map_err(|_unstated| PolicyFailure::InvalidQuestion)?;
        self.stated = Some(choice);
        Ok(command)
    }

    fn submitted(&mut self, _command: &Command, result: SubmissionKind) {
        if let Some(choice) = self.stated.take() {
            self.fallback.record_submission(&choice, result);
        }
    }
}

struct Replayed {
    end: End,
    trail: Vec<[u8; 32]>,
    /// Recorded answers no decision point used.
    unused: usize,
    measured: Vec<Measured>,
}

/// The points of one match to measure during its replay, in submission order, and how.
#[derive(Clone, Copy)]
struct ReplayProbes<'run> {
    game: usize,
    points: &'run [(usize, Seat)],
    measure: Measure,
    mode: Mode,
    inputs: &'run str,
}

/// Replay uses the recorded answers even when probes think on sampled stops.
fn replay(
    played: &Played,
    pool: &[decks::PooledDeck],
    limit: usize,
    trail: bool,
    probes: Option<ReplayProbes<'_>>,
) -> Replayed {
    let (mut session, hypothesis) = open_match(played.spec(), pool);
    let mut players = [Viewer::P1, Viewer::P2]
        .map(|viewer| Replaying::new(viewer, &played.answers[usize::from(viewer == Viewer::P2)]));
    let points = probes.map_or(&[][..], |probes| probes.points);
    let mut wanted = points.iter().copied().peekable();
    let mut measured = Vec::with_capacity(points.len());
    let mut hashes = Vec::new();
    for submission in 0..limit {
        let Ok(seat) = next(&session) else {
            break;
        };
        let sampled = wanted.next_if(|(point, _)| *point == submission);
        if let (Some((_, expected)), Some(probes)) = (sampled, probes) {
            assert_eq!(
                seat, expected,
                "submission {submission} is the other seat's"
            );
            players[at(seat)].probe = Some(Probe {
                point: (probes.game, submission, seat),
                measure: probes.measure,
                mode: probes.mode,
                hypothesis: &hypothesis,
                inputs: probes.inputs,
            });
        }
        let consulted = consult(&mut session, submission, seat, &mut players[at(seat)]);
        if trail {
            hashes.push(hashed(&consulted));
        }
        if sampled.is_some() {
            measured.push(players[at(seat)].measured.take().unwrap());
        }
    }
    assert!(
        wanted.next().is_none(),
        "the replay ended before a sampled point"
    );
    Replayed {
        end: ended(&session),
        trail: hashes,
        unused: players.iter().map(|player| player.answers.len()).sum(),
        measured,
    }
}

/// Replays a match up to its last point, measuring at each.
fn probe_match(
    fixture: &Fixture,
    game: usize,
    points: &[(usize, Seat)],
    measure: Measure,
    mode: Mode,
    pool: &[decks::PooledDeck],
) -> Vec<Measured> {
    let last = points.last().unwrap().0;
    let probes = ReplayProbes {
        game,
        points,
        measure,
        mode,
        inputs: fixture.inputs(measure),
    };
    let played = &fixture.header.games[game];
    replay(played, pool, last.saturating_add(1), false, Some(probes)).measured
}

/// Checks that the recorded answers replay `game` consultation for consultation.
fn check_replay(game: usize, played: &Played, pool: &[decks::PooledDeck], trail: &[[u8; 32]]) {
    let replayed = replay(played, pool, SUBMISSIONS, true, None);
    let first = replayed
        .trail
        .iter()
        .zip(trail)
        .position(|(again, then)| again != then);
    assert!(
        first.is_none() && replayed.trail.len() == trail.len(),
        "match {game}: the replay departs at submission {}",
        first.unwrap_or_else(|| replayed.trail.len().min(trail.len()))
    );
    assert!(
        replayed.end == played.end && replayed.unused == 0,
        "match {game}: the replay ended otherwise or left {} answers",
        replayed.unused
    );
}

/// Draws points from `eligible` as `draw` says.
#[expect(
    clippy::panic,
    reason = "A floor the population cannot meet must stop the generation."
)]
pub(super) fn sample(eligible: &[Eligible], draw: &Draw) -> BTreeSet<usize> {
    let mut rng = ChaCha8Rng::seed_from_u64(draw.seed);
    let mut order: Vec<usize> = (0..eligible.len()).collect();
    order.shuffle(&mut rng);
    let mut chosen = BTreeSet::new();
    let mut held = BTreeMap::<Tag, usize>::new();
    for &(tag, floor) in draw.floors {
        let mut by_game = BTreeMap::<usize, VecDeque<usize>>::new();
        for &index in &order {
            if eligible[index].tags.contains(&tag) && !chosen.contains(&index) {
                by_game
                    .entry(eligible[index].game)
                    .or_default()
                    .push_back(index);
            }
        }
        let mut turns: Vec<_> = by_game.into_values().collect();
        turns.shuffle(&mut rng);
        let mut turns = VecDeque::from(turns);
        while held.get(&tag).copied().unwrap_or_default() < floor {
            let Some(mut group) = turns.pop_front() else {
                panic!(
                    "{}: {} holds {} of its floor {floor}",
                    draw.name,
                    tag.name(),
                    held.get(&tag).copied().unwrap_or_default()
                );
            };
            let index = group.pop_front().unwrap();
            if !group.is_empty() {
                turns.push_back(group);
            }
            chosen.insert(index);
            for credited in &eligible[index].tags {
                let count = held.entry(*credited).or_default();
                *count = count.saturating_add(1);
            }
        }
    }
    for index in order {
        if chosen.len() >= draw.points {
            break;
        }
        chosen.insert(index);
    }
    assert_eq!(chosen.len(), draw.points, "too few decision points");
    chosen
}

pub(super) fn census(eligible: &[Eligible], chosen: &BTreeSet<usize>, draw: &Draw) {
    let mut out = stderr().lock();
    for tag in Tag::ALL {
        let with: Vec<_> = (0..eligible.len())
            .filter(|index| eligible[*index].tags.contains(&tag))
            .collect();
        let games: BTreeSet<_> = with.iter().map(|index| eligible[*index].game).collect();
        let picked = with.iter().filter(|index| chosen.contains(index)).count();
        let floor = draw
            .floors
            .iter()
            .find(|(floored, _)| *floored == tag)
            .map_or(0, |(_, floor)| *floor);
        writeln!(
            out,
            "{} census {:>11}: {} points in {} matches, {picked} chosen, floor {floor}",
            draw.name,
            tag.name(),
            with.len(),
            games.len()
        )
        .unwrap();
    }
}

/// Each point's proof for `measure`, from the same replay and measurement a timed run uses.
fn pin(fixture: &mut Fixture, pool: &[decks::PooledDeck], measure: Measure) {
    let mut proofs = Vec::new();
    for (game, points) in fixture.by_game(measure) {
        let measured = probe_match(fixture, game, &points, measure, Mode::Time, pool);
        proofs.extend(measured.into_iter().map(|run| run.proof));
    }
    let mut proofs = proofs.into_iter();
    for point in &mut fixture.points {
        match measure {
            Measure::Lookahead => point.4 = proofs.next().unwrap(),
            Measure::Expand => {
                if point.5.is_some() {
                    point.5 = Some(proofs.next().unwrap());
                }
            }
        }
    }
    assert!(proofs.next().is_none(), "a proof was left unpinned");
}

fn generate(pool: &[decks::PooledDeck]) -> Fixture {
    let inputs = inputs(pool);
    let mut games = Vec::new();
    let mut eligible = Vec::new();
    for (game, spec) in schedule(Set::Representative, pool).into_iter().enumerate() {
        let (played, points, trail) = drive(game, spec, pool);
        check_replay(game, &played, pool, &trail);
        eligible.extend(points);
        games.push(played);
    }
    writeln!(
        stderr().lock(),
        "thinking: {} decision points across {} matches",
        eligible.len(),
        games.len()
    )
    .unwrap();
    census(&eligible, &BTreeSet::new(), &THINKING);
    let chosen = sample(&eligible, &THINKING);
    census(&eligible, &chosen, &THINKING);
    let mut points: Vec<Point> = chosen
        .into_iter()
        .map(|index| {
            let point = &eligible[index];
            let tags = point.tags.iter().copied().collect();
            (
                point.game,
                point.submission,
                point.seat,
                tags,
                String::new(),
                None,
            )
        })
        .collect();
    points.sort_unstable_by_key(|point| (point.0, point.1));
    for index in expand::select(&points) {
        points[index].5 = Some(String::new());
    }
    let mut fixture = Fixture {
        header: Header {
            proof: String::new(),
            expand_inputs: expand::inputs(&inputs),
            inputs,
            games,
        },
        points,
    };
    pin(&mut fixture, pool, Measure::Lookahead);
    pin(&mut fixture, pool, Measure::Expand);
    fixture.header.proof = fixture.proof();
    fixture
}

/// Generates the set; `verify` compares it with the pinned file, otherwise it is written to
/// `SVE_BENCH_SAMPLED_OUT`.
pub(super) fn pin_set(pool: &[decks::PooledDeck], verify: bool) {
    let fixture = generate(pool);
    let bytes = fixture.jsonl();
    if verify {
        assert!(
            bytes == fs::read_to_string(Fixture::path()).unwrap(),
            "sampled thinking changed; reconstructed proof {}",
            fixture.header.proof
        );
    } else {
        let destination = var_os("SVE_BENCH_SAMPLED_OUT").unwrap();
        fs::write(Path::new(&destination).join("thinking.jsonl"), bytes).unwrap();
    }
    writeln!(
        stderr().lock(),
        "sampled thinking: proof={}",
        fixture.header.proof
    )
    .unwrap();
}

/// Checks the file before anything is timed: its own proof, the inputs it was pinned to, one
/// point per coordinate and the number of expanded points.
fn checked(pool: &[decks::PooledDeck]) -> Fixture {
    let text = fs::read_to_string(Fixture::path()).unwrap();
    let fixture = Fixture::parse(&text);
    assert!(
        fixture.jsonl() == text && fixture.proof() == fixture.header.proof,
        "thinking.jsonl does not match its proof"
    );
    assert!(
        inputs(pool) == fixture.header.inputs,
        "the inputs changed since thinking.jsonl was pinned"
    );
    assert!(
        expand::inputs(&fixture.header.inputs) == fixture.header.expand_inputs
            && fixture.pinned(Measure::Expand).count() == expand::DRAW.points,
        "the expansion changed since thinking.jsonl was pinned"
    );
    // Replay consumes submissions in order and timing pairs the stops with these same rows.
    assert!(
        fixture.points.len() == POINTS
            && fixture
                .points
                .is_sorted_by(|one, next| (one.0, one.1) < (next.0, next.1)),
        "thinking.jsonl does not hold {POINTS} distinct points in match and submission order"
    );
    fixture
}

/// What a timed run keeps of each point besides its times.
struct Row {
    root: bool,
    refusal: &'static str,
    candidates: usize,
    started: u64,
    valued: usize,
    edges: u64,
    rejected: u64,
    faults: u64,
    copies: u64,
}

pub(super) const fn refusal_name(refusal: Option<&SpeculationError>) -> &'static str {
    match refusal {
        None => "none",
        Some(SpeculationError::Unavailable) => "unavailable",
        Some(SpeculationError::Foreign) => "foreign",
        Some(SpeculationError::Unsettled) => "unsettled",
        Some(SpeculationError::Unassumed(_)) => "unassumed",
        Some(SpeculationError::Empty) => "empty",
        Some(SpeculationError::Position) => "position",
    }
}

impl Row {
    fn of(answered: &Answered) -> Self {
        answered.1.as_ref().map_or_else(
            || Self {
                root: false,
                refusal: refusal_name(answered.2.as_ref()),
                candidates: 0,
                started: 0,
                valued: 0,
                edges: 0,
                rejected: 0,
                faults: 0,
                copies: 0,
            },
            |thought| Self {
                root: true,
                refusal: "none",
                candidates: thought.candidates.len(),
                // Lookahead copies once for the root and once for each branch it starts.
                started: thought.meter.copies.saturating_sub(1),
                valued: thought.scores.iter().flatten().count(),
                edges: thought.meter.edges,
                rejected: thought.meter.rejected,
                faults: thought.meter.faults,
                copies: thought.meter.copies,
            },
        )
    }
}

pub(super) const fn candidate_band(candidates: usize) -> &'static str {
    match candidates {
        0 => "candidates_0",
        1 => "candidates_1",
        2..=4 => "candidates_2_4",
        5..=9 => "candidates_5_9",
        _ => "candidates_10_up",
    }
}

pub(super) struct Timed {
    /// CPU time of each point, one list per run.
    runs: Vec<Vec<u64>>,
    lookahead: Vec<Row>,
    expansions: Vec<expand::Summary>,
    /// Points whose measurement no longer matches the pinned proof.
    departed: Vec<(usize, usize, Seat)>,
    wall_ns: u128,
    peak_kib: u64,
    peak_reset: bool,
}

/// Replays each match `runs` times before the next, timing `measure` once at each of its
/// points.
fn time(
    fixture: &Fixture,
    pool: &[decks::PooledDeck],
    measure: Measure,
    mode: Mode,
    runs: usize,
) -> Timed {
    let peak_reset = restart_peak();
    let start = Instant::now();
    let (lookahead_count, expansion_count) = match measure {
        Measure::Lookahead => (POINTS, 0),
        Measure::Expand => (0, expand::DRAW.points),
    };
    let sample_count = lookahead_count.max(expansion_count);
    let mut timed_runs = vec![Vec::with_capacity(sample_count); runs];
    let mut lookahead = Vec::with_capacity(lookahead_count);
    let mut expansions = Vec::with_capacity(expansion_count);
    let mut departed = Vec::new();
    let mut pinned = fixture.pinned(measure);
    for (game, points) in fixture.by_game(measure) {
        let mut first = Vec::new();
        for (run, times) in timed_runs.iter_mut().enumerate() {
            let measured = probe_match(fixture, game, &points, measure, mode, pool);
            times.extend(measured.iter().filter_map(|found| found.cpu));
            if run == 0 {
                first = measured;
            } else {
                // Each replay rebuilds the stop, so an equal outcome alone is insufficient.
                for ((submission, seat), (again, then)) in
                    points.iter().zip(measured.iter().zip(&first))
                {
                    assert!(
                        again.outcome == then.outcome && again.proof == then.proof,
                        "match {game}, submission {submission}, seat {seat:?}: measurement or stop changed on run {}",
                        run.saturating_add(1)
                    );
                }
            }
        }
        for ((point, proof), found) in pinned.by_ref().take(points.len()).zip(first) {
            if found.proof != proof {
                departed.push(point);
            }
            match found.outcome {
                Outcome::Thought(answered) => lookahead.push(Row::of(&answered)),
                Outcome::Expanded(summary) => expansions.push(summary),
            }
        }
    }
    Timed {
        runs: timed_runs,
        lookahead,
        expansions,
        departed,
        wall_ns: start.elapsed().as_nanos(),
        peak_kib: peak_kib().unwrap_or_default(),
        peak_reset,
    }
}

fn groups(fixture: &Fixture, rows: &[Row], values: &[u64]) -> BTreeMap<String, Vec<u64>> {
    let mut groups = BTreeMap::<String, Vec<u64>>::new();
    for ((point, row), &value) in fixture.points.iter().zip(rows).zip(values) {
        for tag in &point.3 {
            groups.entry(tag.name()).or_default().push(value);
        }
        groups
            .entry(candidate_band(row.candidates).to_owned())
            .or_default()
            .push(value);
    }
    groups
}

pub(super) fn identity(fixture: &Fixture, measure: Measure, mode: &str, runs: usize) -> String {
    format!(
        "thinking measure={} mode={mode} runs={runs} proof={}",
        measure.name(),
        fixture.header.proof
    )
}

/// Prints the totals, every group's distribution and one line per point.
fn report(fixture: &Fixture, timed: &Timed, runs: usize) {
    let rows = &timed.lookahead;
    let medians = medians(&timed.runs, POINTS);
    let total = |read: fn(&Row) -> u64| rows.iter().map(read).sum::<u64>();
    let mut out = stdout().lock();
    writeln!(
        out,
        "{} timed_cpu_ns={} median_cpu_ns={} wall_ns={} peak_kib={} peak_reset={} points={} roots={} candidates={} started={} valued={} edges={} rejected={} faults={} copies={}",
        identity(fixture, Measure::Lookahead, "time", runs),
        timed.runs.iter().flatten().sum::<u64>(),
        medians.iter().sum::<u64>(),
        timed.wall_ns,
        timed.peak_kib,
        timed.peak_reset,
        rows.len(),
        total(|row| u64::from(row.root)),
        total(|row| u64::try_from(row.candidates).unwrap()),
        total(|row| row.started),
        total(|row| u64::try_from(row.valued).unwrap()),
        total(|row| row.edges),
        total(|row| row.rejected),
        total(|row| row.faults),
        total(|row| row.copies),
    )
    .unwrap();
    drop(out);
    summary("all", "cpu_ns", medians.clone(), false, None);
    for (tag, values) in groups(fixture, rows, &medians) {
        let group_total = values.iter().sum();
        summary(&tag, "cpu_ns", values, false, Some(group_total));
    }
    let mut lines = stdout().lock();
    for ((point, row), cpu) in fixture.points.iter().zip(rows).zip(&medians) {
        writeln!(
            lines,
            "point {} {} {} cpu_ns={cpu} candidates={} valued={} edges={} copies={} root={} refusal={} started={} rejected={} faults={}",
            point.0,
            point.1,
            seat_name(point.2),
            row.candidates,
            row.valued,
            row.edges,
            row.copies,
            row.root,
            row.refusal,
            row.started,
            row.rejected,
            row.faults,
        )
        .unwrap();
    }
}

/// Times the pinned set: `measure` once on each of its points, `SVE_BENCH_RUNS` times over.
/// Results are valid only after every point matches its proof.
pub(super) fn measure(pool: &[decks::PooledDeck], measure: Measure) {
    let fixture = checked(pool);
    let mode = Mode::from_env();
    let runs = var("SVE_BENCH_RUNS").map_or(1, |value| value.parse().unwrap());
    assert!(runs > 0, "sample runs must be positive");
    let timed = time(&fixture, pool, measure, mode, runs);
    assert!(
        timed.departed.is_empty(),
        "{} points no longer match their proofs, first {:?}",
        timed.departed.len(),
        timed.departed.iter().take(8).collect::<Vec<_>>()
    );
    let points = match measure {
        Measure::Lookahead => timed.lookahead.len(),
        Measure::Expand => timed.expansions.len(),
    };
    match (mode, measure) {
        (Mode::Time, Measure::Lookahead) => report(&fixture, &timed, runs),
        (Mode::Time, Measure::Expand) => expand::report(&fixture, &timed, runs),
        (Mode::Trace, _) => {
            let allocations = counts();
            assert_eq!(
                points.saturating_mul(runs),
                allocations.len(),
                "allocation trace and point counts differ"
            );
            writeln!(
                stdout().lock(),
                "{}",
                identity(&fixture, measure, "trace", runs)
            )
            .unwrap();
            // Each match was traced run after run before the next match.
            let mut allocs = vec![Vec::with_capacity(points); runs];
            let mut reallocs = vec![Vec::with_capacity(points); runs];
            let mut traced = allocations.into_iter();
            for game_points in fixture.by_game(measure).values() {
                for (run_allocs, run_reallocs) in allocs.iter_mut().zip(&mut reallocs) {
                    for count in traced.by_ref().take(game_points.len()) {
                        run_allocs.push(count.allocations);
                        run_reallocs.push(count.reallocations);
                    }
                }
            }
            summary("all", "allocs", medians(&allocs, points), false, None);
            summary("all", "reallocs", medians(&reallocs, points), false, None);
        }
        (Mode::Work, _) => {
            writeln!(
                stdout().lock(),
                "{}",
                identity(&fixture, measure, "work", runs)
            )
            .unwrap();
        }
    }
}

// Whole thinks at a few points of the set as Divan benchmarks, for a simulated CPU that counts
// each benchmark once and cannot replay the whole set in time.

/// Each benchmark thinks at the first point that carries its tag: early, mid-game, late and on
/// the second match.
const TAGS: [&str; 4] = ["payment", "turns_3_4", "quick", "evolution"];

/// Replays a seat's recorded answers, but first times a fresh seat's think on the point's stop.
struct AtPoint<'run, 'bench, 'options> {
    replaying: &'run mut dyn Strategy,
    timed: Option<TimedThink<'run, 'bench, 'options>>,
}

struct TimedThink<'run, 'bench, 'options> {
    bencher: Bencher<'bench, 'options>,
    hypothesis: &'run Hypothesis,
    point: (usize, usize, Seat),
    inputs: &'run str,
    proof: &'run str,
}

impl TimedThink<'_, '_, '_> {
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
        timed: Some(TimedThink {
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
