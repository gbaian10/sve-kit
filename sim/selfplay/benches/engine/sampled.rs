mod decks;
mod report;
mod thinking;

use super::fixture::hex;
use super::matches::ARENA;
use super::measure::Mode;
use alloc::collections::{BTreeMap, BTreeSet, VecDeque};
use alloc::rc::Rc;
use core::cell::{Cell, RefCell};
use core::fmt::Write as _;
use core::iter::{from_fn, once, repeat_with};
use divan::Bencher;
use rand::seq::SliceRandom as _;
use rand::{RngExt as _, SeedableRng as _};
use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::env::{var, var_os};
use std::fs;
use std::io::{Write as _, stderr};
use std::path::Path;
use sve_battle_contract::{Command, RequestId, Seat};
use sve_battle_host::LocalSession;
use sve_engine::game::player::observation::ObservedZone;
use sve_engine::game::player::{
    Hypothesis, Input, QuestionPurpose, QuestionShape, SubmissionKind, Viewer,
};
use sve_engine::ir::Phase;
use sve_engine::policy::{
    Choice, Meter, PolicyFailure, Speculation, Stop, Strategy, THINK_CANDIDATES, THINK_EDGES,
    bench_steps,
};
use sve_selfplay::strategy::Kind;

const COUNT: usize = 2_000;
const GAMES: usize = 48;
const DIVERSE_MINIMUM: usize = 100;
const MAX_DIVERSE_GAMES: usize = 144;
const SUBMISSIONS: usize = 600;
const MATCH_SEED: u64 = 2_824;
const SAMPLE_SEED: u64 = 2_854;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Set {
    Representative,
    Diverse,
}

impl Set {
    const fn name(self) -> &'static str {
        match self {
            Self::Representative => "representative",
            Self::Diverse => "diverse",
        }
    }

    fn fixture(self) -> String {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("benches/engine/sampled");
        fs::read_to_string(path.join(format!("{}.jsonl", self.name()))).unwrap()
    }

    const fn strategies(self, game: usize) -> [Kind; 2] {
        match self {
            Self::Representative => [Kind::Lookahead; 2],
            Self::Diverse if game.is_multiple_of(2) => [Kind::Random, Kind::Basic],
            Self::Diverse => [Kind::Basic, Kind::Random],
        }
    }
}

// All three coordinates are zero-based, including attempts that did not consume an edge.
type Site = (usize, usize, usize);

#[expect(
    clippy::panic,
    reason = "A missing sampled site invalidates the benchmark."
)]
fn check_replayed(set: Set, pending: &VecDeque<Site>) {
    if let Some(&(game, submission, edge)) = pending.front() {
        let name = set.name();
        panic!(
            "sampled {name} did not replay match {game}, submission {submission}, advance {edge}; \
             regenerate with SVE_BENCH_SAMPLED=generate:{name}"
        );
    }
}

#[derive(Clone, Copy, Deserialize, Serialize)]
struct MatchSpec {
    decks: [usize; 2],
    seed: u64,
    chooser: Seat,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Header {
    proof: String,
    games: Vec<MatchSpec>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
enum StopKind {
    MainAction,
    PlayParameter,
    QuickWindow,
    ResolutionChoice,
    RuleChoice,
}

impl StopKind {
    const ALL: [Self; 5] = [
        Self::MainAction,
        Self::PlayParameter,
        Self::QuickWindow,
        Self::ResolutionChoice,
        Self::RuleChoice,
    ];

    const fn name(self) -> &'static str {
        match self {
            Self::MainAction => "main_action",
            Self::PlayParameter => "play_parameter",
            Self::QuickWindow => "quick_window",
            Self::ResolutionChoice => "resolution_choice",
            Self::RuleChoice => "rule_choice",
        }
    }
}

impl From<QuestionPurpose> for StopKind {
    fn from(purpose: QuestionPurpose) -> Self {
        match purpose {
            QuestionPurpose::MainAction => Self::MainAction,
            QuestionPurpose::PlayParameter => Self::PlayParameter,
            QuestionPurpose::QuickWindow => Self::QuickWindow,
            QuestionPurpose::ResolutionChoice => Self::ResolutionChoice,
            QuestionPurpose::RuleChoice => Self::RuleChoice,
        }
    }
}

struct Fixture {
    header: Header,
    // The edge ordinal selects the exact answer within the strategy's deterministic search.
    steps: Vec<(Site, StopKind, String)>,
}

impl Fixture {
    fn parse(text: &str) -> Self {
        let mut lines = text.lines();
        Self {
            header: serde_json::from_str(lines.next().unwrap()).unwrap(),
            steps: lines
                .map(|line| serde_json::from_str(line).unwrap())
                .collect(),
        }
    }

    fn jsonl(&self) -> String {
        let mut text = serde_json::to_string(&self.header).unwrap();
        text.push('\n');
        for step in &self.steps {
            writeln!(text, "{}", serde_json::to_string(step).unwrap()).unwrap();
        }
        text
    }

    fn check_size(&self, set: Set) {
        assert_eq!(self.steps.len(), COUNT, "sample count changed");
        if set == Set::Representative {
            let matches: BTreeSet<_> = self.steps.iter().map(|(site, _, _)| site.0).collect();
            assert!(
                matches.len() >= 40,
                "representative sample covers fewer than 40 matches"
            );
        } else {
            for purpose in StopKind::ALL {
                let count = self
                    .steps
                    .iter()
                    .filter(|(_, kind, _)| *kind == purpose)
                    .count();
                assert!(
                    count >= DIVERSE_MINIMUM,
                    "too few {} steps: {count}",
                    purpose.name()
                );
            }
        }
    }
}

struct Explore {
    driver: Box<dyn Strategy>,
    hypothesis: Hypothesis,
    rng: ChaCha8Rng,
}

impl Strategy for Explore {
    fn viewer(&self) -> Viewer {
        self.driver.viewer()
    }

    fn answer(&mut self, stop: &Stop<'_>) -> Result<Command, PolicyFailure> {
        if matches!(stop.question(), QuestionShape::ActionWindow(_)) {
            let mut meter = Meter::new(THINK_EDGES);
            if let Ok(root) = stop.speculate(&self.hypothesis, self.rng.random(), &mut meter)
                && let Ok(mut listed) = root.candidates(THINK_CANDIDATES)
            {
                // The driving policy still chooses the real move after these sampled branches.
                listed.choices.shuffle(&mut self.rng);
                for choice in listed.choices.iter().take(2) {
                    drop(root.step(choice, &mut meter));
                }
            }
        }
        self.driver.answer(stop)
    }

    fn submitted(&mut self, command: &Command, result: SubmissionKind) {
        self.driver.submitted(command, result);
    }
}

fn open_match(spec: MatchSpec, pool: &[decks::PooledDeck]) -> (LocalSession, Hypothesis) {
    let lineup = spec.decks.map(|index| {
        pool.iter()
            .find(|entry| entry.index == index)
            .unwrap()
            .deck
            .clone()
    });
    let setup = decks::setup(lineup, spec.seed, spec.chooser);
    let hypothesis = (ARENA.assume.as_ref().unwrap())(&setup.decks).unwrap();
    let mut session = (ARENA.open)(&setup).unwrap();
    drop(session.start());
    (session, hypothesis)
}

fn play(
    workload: Set,
    game: usize,
    spec: MatchSpec,
    pool: &[decks::PooledDeck],
    site: &Cell<Site>,
    limit: usize,
) {
    let (mut session, hypothesis) = open_match(spec, pool);
    let [first, second] = workload.strategies(game);
    let seated = |seat, kind: Kind| -> Box<dyn Strategy> {
        let driver = kind.seat_assuming(seat, spec.seed, Some(hypothesis.clone()));
        if kind == Kind::Lookahead {
            driver
        } else {
            let stream = match seat {
                Seat::P1 => spec.seed,
                Seat::P2 => !spec.seed,
            };
            Box::new(Explore {
                driver,
                hypothesis: hypothesis.clone(),
                rng: ChaCha8Rng::seed_from_u64(stream),
            })
        }
    };
    let mut players = [seated(Seat::P1, first), seated(Seat::P2, second)];
    for submission in 0..limit {
        let (seat, player) = match session.game().input(Viewer::P1) {
            Input::Question(_) => (Seat::P1, &mut players[0]),
            Input::Waiting(_) => (Seat::P2, &mut players[1]),
            Input::Finished { .. } => return,
            Input::EngineFault => {
                writeln!(
                    stderr().lock(),
                    "sampled {} match {game}: engine fault at {submission}",
                    workload.name()
                )
                .unwrap();
                return;
            }
        };
        site.set((game, submission, 0));
        let consulted = session.consult(
            seat,
            RequestId::new(format!("r{submission}")),
            player.as_mut(),
        );
        if !consulted.is_ok_and(|answered| answered.sent.is_some()) || session.stopped().is_some() {
            writeln!(
                stderr().lock(),
                "sampled {} match {game}: no continuation at {submission}",
                workload.name()
            )
            .unwrap();
            return;
        }
    }
    if limit == SUBMISSIONS {
        writeln!(
            stderr().lock(),
            "sampled {} match {game}: submission limit {limit}",
            workload.name()
        )
        .unwrap();
    }
}

type MatchPrefix = (usize, MatchSpec, usize);

fn prefixes<I>(games: &[MatchSpec], sites: I) -> Vec<MatchPrefix>
where
    I: IntoIterator<Item = Site>,
{
    let mut limits = BTreeMap::<usize, usize>::new();
    for (game, submission, _) in sites {
        let limit = limits.entry(game).or_default();
        *limit = (*limit).max(submission.saturating_add(1));
    }
    limits
        .into_iter()
        .map(|(game, limit)| (game, games[game], limit))
        .collect()
}

type Outcome = Option<SubmissionKind>;
type Advance<'operation> = dyn FnMut(&mut Speculation) -> Outcome + 'operation;

fn walk<T, F, I>(set: Set, games: I, pool: &[decks::PooledDeck], state: T, mut visit: F) -> T
where
    T: 'static,
    I: IntoIterator<Item = MatchPrefix>,
    F: FnMut(&mut T, Site, &mut Speculation, &Choice, &mut Advance<'_>) -> Outcome + 'static,
{
    let site = Rc::new(Cell::<Site>::new((0, 0, 0)));
    let state = Rc::new(RefCell::new(state));
    let capture = Rc::clone(&state);
    let position = Rc::clone(&site);
    bench_steps::observe(
        Box::new(move |branch, choice, advance| {
            let here = position.get();
            position.set((here.0, here.1, here.2.saturating_add(1)));
            visit(&mut capture.borrow_mut(), here, branch, choice, advance)
        }),
        || {
            for (game, spec, limit) in games {
                play(set, game, spec, pool, &site, limit);
            }
        },
    );
    Rc::into_inner(state).unwrap().into_inner()
}

fn schedule(set: Set, pool: &[decks::PooledDeck]) -> Vec<MatchSpec> {
    let mut rng = ChaCha8Rng::seed_from_u64(MATCH_SEED);
    let total: u64 = pool.iter().map(|entry| entry.weight).sum();
    let mut diverse: Vec<_> = pool.iter().map(|entry| entry.index).collect();
    diverse.shuffle(&mut rng);
    let mut diverse = diverse.into_iter().cycle();
    let games = if set == Set::Representative {
        GAMES
    } else {
        MAX_DIVERSE_GAMES
    };
    repeat_with(|| {
        let decks = match set {
            Set::Representative => [(); 2].map(|()| {
                let mut draw = rng.random_range(0..total);
                pool.iter()
                    .find(|entry| {
                        let pick = draw < entry.weight;
                        draw = draw.saturating_sub(entry.weight);
                        pick
                    })
                    .unwrap()
                    .index
            }),
            Set::Diverse => [(); 2].map(|()| diverse.next().unwrap()),
        };
        MatchSpec {
            decks,
            seed: rng.random(),
            chooser: if rng.random() { Seat::P1 } else { Seat::P2 },
        }
    })
    .take(games)
    .collect()
}

const fn advanced(result: Outcome) -> bool {
    matches!(
        result,
        Some(SubmissionKind::Applied | SubmissionKind::Cancelled | SubmissionKind::Reverted)
    )
}

fn stop(shape: QuestionShape) -> String {
    match shape {
        QuestionShape::ActionWindow(_) => "MainAction".into(),
        QuestionShape::Opening(stage) => variant(&format!("{stage:?}")).to_owned(),
        QuestionShape::Evolution(stage) => format!("Evolution{}", variant(&format!("{stage:?}"))),
        QuestionShape::Closing(stage) => format!("Closing{}", variant(&format!("{stage:?}"))),
        QuestionShape::Decision(shape) => variant(&format!("{shape:?}")).to_owned(),
    }
}

fn variant(debug: &str) -> &str {
    debug.split(['(', ' ', '{']).next().unwrap()
}

type Stratum = (String, &'static str, u64, u64);
type Strata = BTreeMap<StopKind, BTreeMap<Stratum, Vec<Site>>>;

#[expect(
    clippy::integer_division,
    reason = "The strata use whole turn and field-size bands."
)]
fn stratum(branch: &Speculation, shape: QuestionShape) -> Stratum {
    let seen = branch.observation().unwrap();
    let turn = seen.turn.elapsed_turns.iter().copied().max().unwrap();
    let phase = match seen.turn.phase {
        None => "opening",
        Some(Phase::Start) => "start",
        Some(Phase::Main) => "main",
        Some(Phase::End) => "end",
    };
    let field: u64 = seen
        .players
        .iter()
        .flat_map(|player| &player.zones)
        .filter(|zone| zone.kind == ObservedZone::Field)
        .map(|zone| zone.count)
        .sum();
    (stop(shape), phase, turn.saturating_sub(1) / 3, field / 3)
}

fn balanced(groups: &mut VecDeque<Vec<Site>>) -> impl Iterator<Item = Site> + '_ {
    from_fn(move || {
        while let Some(mut group) = groups.pop_front() {
            if let Some(site) = group.pop() {
                if !group.is_empty() {
                    groups.push_back(group);
                }
                return Some(site);
            }
        }
        None
    })
}

fn shuffled<K>(groups: BTreeMap<K, Vec<Site>>, rng: &mut ChaCha8Rng) -> VecDeque<Vec<Site>>
where
    K: Ord,
{
    let mut groups: Vec<_> = groups.into_values().collect();
    for group in &mut groups {
        group.shuffle(rng);
    }
    groups.shuffle(rng);
    groups.into()
}

fn diverse_ready(strata: &Strata) -> bool {
    let totals = StopKind::ALL.map(|kind| {
        strata
            .get(&kind)
            .map_or(0, |groups| groups.values().map(Vec::len).sum())
    });
    totals.iter().all(|&count| count >= DIVERSE_MINIMUM) && totals.iter().sum::<usize>() >= COUNT
}

fn sample_diverse(strata: Strata, rng: &mut ChaCha8Rng) -> Vec<Site> {
    let mut strata: Vec<_> = strata
        .into_values()
        .map(|groups| shuffled(groups, rng))
        .collect();
    let mut selected = Vec::with_capacity(COUNT);
    for groups in &mut strata {
        selected.extend(balanced(groups).take(DIVERSE_MINIMUM));
    }
    let remaining = COUNT.saturating_sub(selected.len());
    let mut groups: Vec<_> = strata.into_iter().flatten().collect();
    groups.shuffle(rng);
    selected.extend(balanced(&mut groups.into()).take(remaining));
    selected
}

#[expect(
    clippy::use_debug,
    reason = "As with speculation.json, proof hashes typed observations and answers."
)]
fn pin(set: Set, games: &[MatchSpec], pool: &[decks::PooledDeck], sites: Vec<Site>) -> Fixture {
    let mut digest = Sha256::new();
    digest.update(serde_json::to_vec(games).unwrap());
    let (pending, steps, digest) = walk(
        set,
        prefixes(games, sites.iter().copied()),
        pool,
        (VecDeque::from(sites), Vec::new(), digest),
        |(pending, steps, digest), site, branch, choice, advance| {
            if pending.front() != Some(&site) {
                return advance(branch);
            }
            pending.pop_front().unwrap();
            let question = branch.bench_question().unwrap();
            let kind = StopKind::from(question.purpose);
            let before = format!(
                "{site:?}\n{:?}\n{:?}\n{choice:?}",
                question,
                branch.observation()
            );
            let result = advance(branch);
            assert!(advanced(result), "sample {site:?} did not advance");
            let mut evidence = before;
            write!(
                evidence,
                "\n{result:?}\n{:?}\n{:?}",
                branch.standing(),
                branch.observation()
            )
            .unwrap();
            digest.update(hex(evidence.as_bytes()));
            steps.push((site, kind, stop(question.shape)));
            result
        },
    );
    check_replayed(set, &pending);
    let mut proof = String::new();
    for byte in digest.finalize() {
        write!(proof, "{byte:02x}").unwrap();
    }
    Fixture {
        header: Header {
            games: games.to_vec(),
            proof,
        },
        steps,
    }
}

fn generate(set: Set, pool: &[decks::PooledDeck]) -> Fixture {
    let mut games = schedule(set, pool);
    let mut rng = ChaCha8Rng::seed_from_u64(SAMPLE_SEED);
    let (mut sites, eligible) = match set {
        Set::Representative => {
            let full = games
                .iter()
                .copied()
                .enumerate()
                .map(|(index, game)| (index, game, SUBMISSIONS));
            let mut edges = walk(
                set,
                full,
                pool,
                Vec::new(),
                |edges, site, branch, _, advance| {
                    let result = advance(branch);
                    if advanced(result) {
                        edges.push(site);
                    }
                    result
                },
            );
            edges.shuffle(&mut rng);
            let eligible = edges.len();
            edges.truncate(COUNT);
            (edges, eligible)
        }
        Set::Diverse => {
            let mut strata = Strata::new();
            let mut used = 0;
            for (index, game) in games.iter().enumerate() {
                strata = walk(
                    set,
                    once((index, *game, SUBMISSIONS)),
                    pool,
                    strata,
                    |groups, site, branch, _, advance| {
                        let label = branch.bench_question().map(|question| {
                            (
                                StopKind::from(question.purpose),
                                stratum(branch, question.shape),
                            )
                        });
                        let result = advance(branch);
                        if let Some((kind, key)) = label.filter(|_| advanced(result)) {
                            groups
                                .entry(kind)
                                .or_default()
                                .entry(key)
                                .or_default()
                                .push(site);
                        }
                        result
                    },
                );
                used = index.saturating_add(1);
                if used >= GAMES && diverse_ready(&strata) {
                    break;
                }
            }
            games.truncate(used);
            assert!(
                diverse_ready(&strata),
                "diverse schedule did not reach every native question purpose"
            );
            let eligible = strata
                .values()
                .flat_map(BTreeMap::values)
                .map(Vec::len)
                .sum();
            (sample_diverse(strata, &mut rng), eligible)
        }
    };
    sites.sort_unstable();
    assert_eq!(sites.len(), COUNT, "too few eligible edges");
    writeln!(
        stderr().lock(),
        "sampled {}: {} of {eligible} edges across {} matches",
        set.name(),
        COUNT,
        games.len()
    )
    .unwrap();
    pin(set, &games, pool, sites)
}

#[expect(
    clippy::panic,
    reason = "An unknown sampled workload or action invalidates the run."
)]
pub(super) fn run(action: &str) {
    let pool = decks::load();
    assert!(
        pool.len() >= 2,
        "the public pool admits fewer than two decks"
    );
    match action {
        "generate:thinking" => thinking::pin_set(&pool, false),
        "thinking" => thinking::measure(&pool, thinking::Measure::Lookahead),
        "thinking:expand" => thinking::measure(&pool, thinking::Measure::Expand),
        "generate" | "generate:representative" | "generate:diverse" | "verify" => {
            let sets: &[_] = match action {
                "generate:representative" => &[Set::Representative],
                "generate:diverse" => &[Set::Diverse],
                _ => &[Set::Representative, Set::Diverse],
            };
            for &set in sets {
                let fixture = if action == "verify" {
                    let pinned = Fixture::parse(&set.fixture());
                    pin(
                        set,
                        &pinned.header.games,
                        &pool,
                        pinned.steps.into_iter().map(|(site, _, _)| site).collect(),
                    )
                } else {
                    generate(set, &pool)
                };
                fixture.check_size(set);
                let bytes = fixture.jsonl();
                if action == "verify" {
                    assert!(
                        bytes == set.fixture(),
                        "sampled {} changed; reconstructed proof {}; \
                         regenerate with SVE_BENCH_SAMPLED=generate:{}",
                        set.name(),
                        fixture.header.proof,
                        set.name(),
                    );
                } else {
                    let destination = var_os("SVE_BENCH_SAMPLED_OUT").unwrap();
                    fs::write(
                        Path::new(&destination).join(format!("{}.jsonl", set.name())),
                        bytes,
                    )
                    .unwrap();
                }
                writeln!(
                    stderr().lock(),
                    "sampled {}: proof={}",
                    set.name(),
                    fixture.header.proof
                )
                .unwrap();
            }
            if matches!(action, "generate" | "verify") {
                thinking::pin_set(&pool, action == "verify");
            }
        }
        "representative" | "diverse" => {
            let set = if action == "representative" {
                Set::Representative
            } else {
                Set::Diverse
            };
            let fixture = Fixture::parse(&set.fixture());
            fixture.check_size(set);
            let checked = pin(
                set,
                &fixture.header.games,
                &pool,
                fixture.steps.iter().map(|(site, _, _)| *site).collect(),
            );
            assert!(
                checked.header.proof == fixture.header.proof && checked.steps == fixture.steps,
                "sampled {} did not reproduce the pinned edges (expected proof {}, reconstructed {}); \
                 regenerate with SVE_BENCH_SAMPLED=generate:{}",
                set.name(),
                fixture.header.proof,
                checked.header.proof,
                set.name(),
            );
            let mode = Mode::from_env();
            let default_runs = match (mode, set) {
                (Mode::Time, Set::Representative) => 2,
                (Mode::Time, Set::Diverse) => 3,
                _ => 1,
            };
            let runs = var("SVE_BENCH_RUNS").map_or(default_runs, |value| value.parse().unwrap());
            report::run(set, &pool, &fixture, mode, runs);
        }
        _ => panic!("unknown SVE_BENCH_SAMPLED {action}"),
    }
}

// The first edges of the representative set as one Divan benchmark. A simulated CPU counts a
// benchmark once and runs about 50 times slower, so the whole set is out of reach there.

/// Leading edges of `representative.jsonl`.
const STEPS: usize = 64;

type Captured = (Speculation, Choice, Outcome);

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
    check_replayed(Set::Representative, &pending);
    let captured: Vec<_> = captured
        .into_iter()
        .zip(pinned)
        .map(|((edge, kind, shape), (site, pinned_kind, pinned_shape))| {
            assert!(
                kind == *pinned_kind && shape == *pinned_shape,
                "sample {site:?} reached another question; \
                 regenerate with SVE_BENCH_SAMPLED=generate:representative"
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
