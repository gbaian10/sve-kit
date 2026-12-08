//! The deep-chain expansion, the thinking set's second measurement. At part of the set's points
//! it searches best first through the public speculation API alone. It keeps stepping from what
//! earlier steps reached: further actions of the same turn, then later turns. So it also times
//! branching and observing again from supposed positions, which a one-step think never does.

use super::super::super::fixture::hex;
use super::super::super::measure::{Mode, cpu_ns, trace, work};
use super::super::report::{medians, summary};
use super::{
    Draw, Eligible, Fixture, Measure, Measured, Outcome, Point, Probe, Tag, Timed, candidate_band,
    census, identity, refusal_name, sample, seat_name, think_seed,
};
use alloc::collections::{BTreeMap, BTreeSet, BinaryHeap};
use core::cmp::Reverse;
use core::fmt;
use core::fmt::Write as _;
use divan::black_box;
use sha2::{Digest as _, Sha256};
use std::io::{Write as _, stdout};
use sve_battle_contract::Seat;
use sve_engine::game::player::observation::Observation;
use sve_engine::game::player::{Hypothesis, SpeculationError, SubmissionKind, Viewer};
use sve_engine::policy::{
    Candidates, Meter, PolicyFailure, Speculation, Standing, Stop, THINK_CANDIDATES, material,
};

/// Answers one expansion lets the rules take up, as a think's meter counts them: decision
/// edges and faults, never refused answers.
const BUDGET: u64 = 300;
/// The fewest expanded points each tag must hold. Pinned from the first census over the
/// thinking set's points, as that set's own floors are.
const FLOORS: [(Tag, usize); 10] = [
    (Tag::Turns1To2, 20),
    (Tag::Turns3To4, 20),
    (Tag::Turns5To6, 20),
    (Tag::Turns7Up, 20),
    (Tag::Payment, 20),
    (Tag::Target, 20),
    (Tag::Trigger, 20),
    (Tag::Quick, 20),
    (Tag::Evolution, 20),
    (Tag::Terminal, 10),
];
/// How the expanded points are drawn from the thinking set's.
pub(super) const DRAW: Draw = Draw {
    name: "thinking expand",
    seed: 2_862,
    floors: &FLOORS,
    points: 300,
};

/// The expansion's own pin, made from the thinking set's with the budget, the candidate limit
/// and the draw of its points. The thinking set's pin, and so every lookahead proof, stays.
pub(super) fn inputs(thinking: &str) -> String {
    hex(format!(
        "{thinking}\n{BUDGET} {THINK_CANDIDATES} {} {} {:?}",
        DRAW.seed, DRAW.points, DRAW.floors
    )
    .as_bytes())
}

/// The thinking set's points to expand, as indices into them.
pub(super) fn select(points: &[Point]) -> BTreeSet<usize> {
    let eligible: Vec<_> = points
        .iter()
        .map(|point| Eligible {
            game: point.0,
            submission: point.1,
            seat: point.2,
            tags: point.3.iter().copied().collect(),
        })
        .collect();
    census(&eligible, &BTreeSet::new(), &DRAW);
    let chosen = sample(&eligible, &DRAW);
    census(&eligible, &chosen, &DRAW);
    chosen
}

/// Why an expansion stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ended {
    /// The stop could not be speculated on.
    Refused,
    /// The meter let the rules take up no further answer.
    Budget,
    /// No node was left to take.
    Frontier,
}

impl Ended {
    const fn name(self) -> &'static str {
        match self {
            Self::Refused => "refused",
            Self::Budget => "budget",
            Self::Frontier => "frontier",
        }
    }
}

/// What a taken node listed.
#[derive(Debug)]
#[expect(
    dead_code,
    reason = "The trace is read through `Debug`, for the proof."
)]
enum Listing {
    /// The answers available to step, in the shared candidate order.
    Listed(Candidates),
    /// Its list could not be made.
    Failed(PolicyFailure),
    /// The list was empty even though the node might still be asking for an answer.
    Leaf {
        partial: bool,
        standing: Box<Standing>,
    },
}

impl Listing {
    fn of(node: &Speculation) -> Self {
        match node.candidates(THINK_CANDIDATES) {
            Ok(listed) if listed.choices.is_empty() => Self::Leaf {
                partial: listed.partial,
                standing: Box::new(node.standing()),
            },
            Ok(listed) => Self::Listed(listed),
            Err(failure) => Self::Failed(failure),
        }
    }
}

/// A node taken from the frontier. Node 0 is the root; added node `n` is node `n + 1`.
#[derive(Debug)]
struct Taken {
    node: usize,
    listing: Listing,
}

/// One listed answer stepped from a taken node.
#[derive(Debug)]
#[expect(
    dead_code,
    reason = "The trace is read through `Debug`, for the proof."
)]
struct Stepped {
    node: usize,
    candidate: usize,
    /// What became of the answer; `None` when the node asked no seat and nothing was submitted.
    kind: Option<SubmissionKind>,
    returned: bool,
    settled: bool,
    /// Faults charged to the step. An answer the rules applied can still fault while its play
    /// settles, which `kind` does not show.
    faults: u64,
    /// The node the step added, when it was valued.
    added: Option<usize>,
}

/// A node a step added, with its value and the observation it was valued on.
#[derive(Debug)]
#[expect(
    dead_code,
    reason = "The trace is read through `Debug`, for the proof."
)]
struct Added {
    parent: usize,
    candidate: usize,
    value: i64,
    seen: Observation,
}

/// Where a game the expansion left stood, read after timing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stood {
    /// A seat must answer.
    Asked,
    /// The rules ended the game; no winner is a draw.
    Finished(Option<Viewer>),
    Fault,
}

impl Stood {
    fn of(game: &Speculation) -> Self {
        match game.standing() {
            Standing::Asked { .. } => Self::Asked,
            Standing::Finished { winner } => Self::Finished(winner),
            Standing::Fault => Self::Fault,
        }
    }
}

/// Everything one expansion did, in order.
#[derive(Debug)]
struct Expansion {
    refusal: Option<SpeculationError>,
    taken: Vec<Taken>,
    steps: Vec<Stepped>,
    added: Vec<Added>,
    meter: Meter,
    ended: Ended,
    /// Where each node never taken stood, by node number. An added node keeps only what its
    /// seat saw, which does not tell whether the game had ended.
    untaken: Vec<(usize, Stood)>,
    /// Where each step that did not settle stopped, by step number: its charged faults miss a
    /// game that could not go on without one.
    unsettled: Vec<(usize, Stood)>,
}

/// The games an expansion leaves for after timing, by node or step number: the nodes it never
/// took and the games of the steps that did not settle.
#[derive(Default)]
struct Left {
    nodes: Vec<(usize, Speculation)>,
    steps: Vec<(usize, Speculation)>,
}

fn stood(games: &[(usize, Speculation)]) -> Vec<(usize, Stood)> {
    games
        .iter()
        .map(|(number, game)| (*number, Stood::of(game)))
        .collect()
}

/// The nodes not yet taken, ordered by value, and the nodes added so far.
struct Frontier {
    /// Each node by number, until it is taken.
    nodes: Vec<Option<Speculation>>,
    /// The value and number of each node not yet taken.
    open: BinaryHeap<(i64, Reverse<usize>)>,
    added: Vec<Added>,
}

impl Frontier {
    fn new(root: Speculation) -> Self {
        Self {
            nodes: vec![Some(root)],
            open: BinaryHeap::from([(0_i64, Reverse(0_usize))]),
            added: Vec::new(),
        }
    }

    /// The highest-valued node not yet taken, the earliest added on a tie, and its number.
    #[expect(
        clippy::unwrap_in_result,
        reason = "A number in `open` names a node that has not been taken."
    )]
    fn take(&mut self) -> Option<(usize, Speculation)> {
        let (_, Reverse(index)) = self.open.pop()?;
        Some((index, self.nodes[index].take().unwrap()))
    }

    /// Adds the game a step reached, valued on what its seat sees, and returns its number.
    fn add(
        &mut self,
        parent: usize,
        candidate: usize,
        after: Speculation,
        seen: Observation,
    ) -> usize {
        let value = material(&seen);
        let index = self.nodes.len();
        self.open.push((value, Reverse(index)));
        self.nodes.push(Some(after));
        self.added.push(Added {
            parent,
            candidate,
            value,
            seen,
        });
        index
    }
}

fn expand(stop: &Stop<'_>, hypothesis: &Hypothesis, seed: u64) -> (Expansion, Left) {
    let mut meter = Meter::new(BUDGET);
    let mut expansion = Expansion {
        refusal: None,
        taken: Vec::new(),
        steps: Vec::new(),
        added: Vec::new(),
        meter,
        ended: Ended::Refused,
        untaken: Vec::new(),
        unsettled: Vec::new(),
    };
    let root = match stop.speculate(hypothesis, seed, &mut meter) {
        Ok(root) => root,
        Err(refusal) => {
            expansion.refusal = Some(refusal);
            expansion.meter = meter;
            return (expansion, Left::default());
        }
    };
    let mut frontier = Frontier::new(root);
    let mut left = Left::default();
    let mut taken = Vec::new();
    let mut steps = Vec::new();
    let ended = 'expanding: loop {
        // The last step can exhaust the budget and the frontier at the same time.
        if meter.left() == 0 {
            break Ended::Budget;
        }
        let Some((index, node)) = frontier.take() else {
            break Ended::Frontier;
        };
        taken.push(Taken {
            node: index,
            listing: Listing::of(&node),
        });
        let Some(Taken {
            listing: Listing::Listed(listed),
            ..
        }) = taken.last()
        else {
            continue;
        };
        for (candidate, choice) in listed.choices.iter().enumerate() {
            if meter.left() == 0 {
                break 'expanding Ended::Budget;
            }
            let charged = meter.faults;
            let mut stepped = Stepped {
                node: index,
                candidate,
                kind: None,
                returned: false,
                settled: false,
                faults: 0,
                added: None,
            };
            if let Some(carried) = node.step(choice, &mut meter) {
                stepped.kind = Some(carried.kind);
                stepped.returned = carried.returned;
                stepped.settled = carried.settled;
                let taken_up = matches!(
                    carried.kind,
                    SubmissionKind::Applied | SubmissionKind::Cancelled
                );
                if carried.settled {
                    if taken_up
                        && !carried.returned
                        && let Some(seen) = carried.after.observation()
                    {
                        stepped.added = Some(frontier.add(index, candidate, carried.after, seen));
                    }
                } else {
                    left.steps.push((steps.len(), carried.after));
                }
            }
            stepped.faults = meter.faults.saturating_sub(charged);
            steps.push(stepped);
        }
    };
    let Frontier { nodes, added, .. } = frontier;
    left.nodes = nodes
        .into_iter()
        .enumerate()
        .filter_map(|(number, game)| game.map(|game| (number, game)))
        .collect();
    expansion.taken = taken;
    expansion.steps = steps;
    expansion.added = added;
    expansion.meter = meter;
    expansion.ended = ended;
    (expansion, left)
}

/// Feeds formatted text straight into a hash, so a trace is hashed without being held whole.
struct Hashing(Sha256);

impl fmt::Write for Hashing {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.0.update(s);
        Ok(())
    }
}

/// The point's proof: the expansion's pin, the point's coordinates, the stop's observation and
/// question, and the whole trace, with the observation of every node it valued.
#[expect(
    clippy::use_debug,
    reason = "The proof covers the stop and the trace as Rust shows them."
)]
fn proof(
    inputs: &str,
    point: (usize, usize, Seat),
    stop: &Stop<'_>,
    expansion: &Expansion,
) -> String {
    let (game, submission, seat) = point;
    let mut hashing = Hashing(Sha256::new());
    write!(
        hashing,
        "expand\n{inputs}\n{game} {submission} {seat:?}\n{:?}\n{:?}\n{expansion:?}",
        stop.observation(),
        stop.question()
    )
    .unwrap();
    // 64 bits name a drift at a fixed coordinate; the header proof covers the whole file.
    hashing
        .0
        .finalize()
        .iter()
        .take(8)
        .flat_map(|byte| [byte >> 4_u8, byte & 15])
        .filter_map(|nibble| char::from_digit(u32::from(nibble), 16))
        .collect()
}

fn count(items: usize) -> u64 {
    u64::try_from(items).unwrap()
}

/// What a report keeps of one expansion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::sampled) struct Summary {
    refusal: &'static str,
    ended: Ended,
    /// Nodes taken, and those of them that listed answers to step.
    taken: u64,
    listed: u64,
    candidates: u64,
    root_candidates: usize,
    /// Taken nodes that listed nothing because the game had ended or faulted, or because no
    /// answer to its open question could be listed; and lists that could not be made.
    finished: u64,
    faulted: u64,
    unlisted: u64,
    failed: u64,
    steps: u64,
    /// Steps valued and added; settled steps for which no observation was returned;
    /// answers not submitted because the node asked no seat.
    valued: u64,
    unobserved: u64,
    unasked: u64,
    /// The deepest node added, the nodes added in their parent's turn and the longest run of
    /// such steps down one path.
    depth: u64,
    same_turn: u64,
    chain: u64,
    /// Nodes never taken, and of them the games that had ended; steps that did not settle, and
    /// of them the games that had faulted.
    untaken: u64,
    untaken_finished: u64,
    unsettled: u64,
    unsettled_faulted: u64,
    meter: Meter,
}

impl Summary {
    /// Counts the trace. A node is in its parent's turn when the same seat's turn is running
    /// and neither seat has begun another one.
    fn of(expansion: &Expansion, root: &Observation) -> Self {
        let mut summary = Self {
            refusal: refusal_name(expansion.refusal.as_ref()),
            ended: expansion.ended,
            taken: count(expansion.taken.len()),
            listed: 0,
            candidates: 0,
            root_candidates: 0,
            finished: 0,
            faulted: 0,
            unlisted: 0,
            failed: 0,
            steps: count(expansion.steps.len()),
            valued: count(expansion.added.len()),
            unobserved: 0,
            unasked: 0,
            depth: 0,
            same_turn: 0,
            chain: 0,
            untaken: count(expansion.untaken.len()),
            untaken_finished: count(
                expansion
                    .untaken
                    .iter()
                    .filter(|(_, stood)| matches!(stood, Stood::Finished(_)))
                    .count(),
            ),
            unsettled: count(expansion.unsettled.len()),
            unsettled_faulted: count(
                expansion
                    .unsettled
                    .iter()
                    .filter(|(_, stood)| *stood == Stood::Fault)
                    .count(),
            ),
            meter: expansion.meter,
        };
        for taken in &expansion.taken {
            let tally = match &taken.listing {
                Listing::Listed(listed) => {
                    if taken.node == 0 {
                        summary.root_candidates = listed.choices.len();
                    }
                    summary.candidates = summary
                        .candidates
                        .saturating_add(count(listed.choices.len()));
                    &mut summary.listed
                }
                Listing::Failed(_) => &mut summary.failed,
                Listing::Leaf { standing, .. } => match **standing {
                    Standing::Finished { .. } => &mut summary.finished,
                    Standing::Fault => &mut summary.faulted,
                    Standing::Asked { .. } => &mut summary.unlisted,
                },
            };
            *tally = tally.saturating_add(1);
        }
        for step in &expansion.steps {
            let unobserved = step.settled && !step.returned && step.added.is_none();
            let tally = match step.kind {
                None => &mut summary.unasked,
                Some(SubmissionKind::Applied | SubmissionKind::Cancelled) if unobserved => {
                    &mut summary.unobserved
                }
                Some(
                    SubmissionKind::Applied
                    | SubmissionKind::Cancelled
                    | SubmissionKind::Reverted
                    | SubmissionKind::Rejected
                    | SubmissionKind::EngineFault,
                ) => continue,
            };
            *tally = tally.saturating_add(1);
        }
        let turn = |seen: &Observation| (seen.turn.active, seen.turn.elapsed_turns);
        // Each node's turn, depth and run of steps within one turn, by node number.
        let mut nodes = vec![(turn(root), 0_u64, 0_u64)];
        for added in &expansion.added {
            let (parent_turn, parent_depth, parent_chain) = nodes[added.parent];
            let same = turn(&added.seen) == parent_turn;
            let depth = parent_depth.saturating_add(1);
            let chain = if same {
                parent_chain.saturating_add(1)
            } else {
                0
            };
            summary.depth = summary.depth.max(depth);
            summary.chain = summary.chain.max(chain);
            summary.same_turn = summary.same_turn.saturating_add(u64::from(same));
            nodes.push((turn(&added.seen), depth, chain));
        }
        summary
    }
}

/// Times one expansion from the stop, then proves and counts it while the stop is the host's.
/// Where the games it left stood is read between two timed spans, so the time still covers
/// freeing every game it made. The trace, with every observation it keeps, is freed untimed.
pub(super) fn run(probe: Probe<'_>, stop: &Stop<'_>) -> Measured {
    let (game, submission, _) = probe.point;
    let seed = think_seed(game, submission);
    let expanding = || expand(stop, probe.hypothesis, seed);
    let mut cpu = None;
    let (mut expansion, left) = match probe.mode {
        Mode::Time => {
            let start = cpu_ns();
            let expanded = black_box(expanding());
            cpu = Some(cpu_ns().saturating_sub(start));
            expanded
        }
        Mode::Trace => trace(expanding),
        Mode::Work => work(&format!("thinking:expand:{game}:{submission}"), expanding),
    };
    expansion.untaken = stood(&left.nodes);
    expansion.unsettled = stood(&left.steps);
    // Freeing the games is part of the expansion's cost; reading where they stood is not.
    let start = cpu_ns();
    drop(black_box(left));
    let freed = cpu_ns().saturating_sub(start);
    Measured {
        cpu: cpu.map(|spent| spent.saturating_add(freed)),
        outcome: Outcome::Expanded(Summary::of(&expansion, stop.observation())),
        proof: proof(probe.inputs, probe.point, stop, &expansion),
    }
}

fn groups(points: &[&Point], found: &[Summary], values: &[u64]) -> BTreeMap<String, Vec<u64>> {
    let mut groups = BTreeMap::<String, Vec<u64>>::new();
    for ((point, expansion), &value) in points.iter().zip(found).zip(values) {
        for tag in &point.3 {
            groups.entry(tag.name()).or_default().push(value);
        }
        groups
            .entry(format!("ended_{}", expansion.ended.name()))
            .or_default()
            .push(value);
        groups
            .entry(candidate_band(expansion.root_candidates).to_owned())
            .or_default()
            .push(value);
    }
    groups
}

fn report_totals(fixture: &Fixture, timed: &Timed, runs: usize, medians: &[u64]) {
    let found = &timed.expansions;
    let total = |read: fn(&Summary) -> u64| found.iter().map(read).sum::<u64>();
    let most = |read: fn(&Summary) -> u64| found.iter().map(read).max().unwrap_or(0);
    let ended = |reason| {
        found
            .iter()
            .filter(|expansion| expansion.ended == reason)
            .count()
    };
    let mut out = stdout().lock();
    writeln!(
        out,
        "{} timed_cpu_ns={} median_cpu_ns={} wall_ns={} peak_kib={} peak_reset={} points={} ended_budget={} ended_frontier={} ended_refused={} taken={} listed={} steps={} valued={} unobserved={} unasked={} finished={} faulted={} unlisted={} failed={} same_turn={} depth_max={} chain_max={} edges={} rejected={} faults={} copies={} candidates={} untaken={} untaken_finished={} unsettled={} unsettled_faulted={}",
        identity(fixture, Measure::Expand, "time", runs),
        timed.runs.iter().flatten().sum::<u64>(),
        medians.iter().sum::<u64>(),
        timed.wall_ns,
        timed.peak_kib,
        timed.peak_reset,
        found.len(),
        ended(Ended::Budget),
        ended(Ended::Frontier),
        ended(Ended::Refused),
        total(|expansion| expansion.taken),
        total(|expansion| expansion.listed),
        total(|expansion| expansion.steps),
        total(|expansion| expansion.valued),
        total(|expansion| expansion.unobserved),
        total(|expansion| expansion.unasked),
        total(|expansion| expansion.finished),
        total(|expansion| expansion.faulted),
        total(|expansion| expansion.unlisted),
        total(|expansion| expansion.failed),
        total(|expansion| expansion.same_turn),
        most(|expansion| expansion.depth),
        most(|expansion| expansion.chain),
        total(|expansion| expansion.meter.edges),
        total(|expansion| expansion.meter.rejected),
        total(|expansion| expansion.meter.faults),
        total(|expansion| expansion.meter.copies),
        total(|expansion| expansion.candidates),
        total(|expansion| expansion.untaken),
        total(|expansion| expansion.untaken_finished),
        total(|expansion| expansion.unsettled),
        total(|expansion| expansion.unsettled_faulted),
    )
    .unwrap();
}

pub(super) fn report(fixture: &Fixture, timed: &Timed, runs: usize) {
    let found = &timed.expansions;
    let points: Vec<_> = fixture
        .points
        .iter()
        .filter(|point| point.5.is_some())
        .collect();
    let medians = medians(&timed.runs, found.len());
    report_totals(fixture, timed, runs, &medians);
    summary("all", "cpu_ns", medians.clone(), false, None);
    for (group, values) in groups(&points, found, &medians) {
        let group_total = values.iter().sum();
        summary(&group, "cpu_ns", values, false, Some(group_total));
    }
    let figures = |read: fn(&Summary) -> u64| -> Vec<u64> { found.iter().map(read).collect() };
    summary(
        "all",
        "depth",
        figures(|expansion| expansion.depth),
        false,
        None,
    );
    summary(
        "all",
        "same_turn",
        figures(|expansion| expansion.same_turn),
        false,
        None,
    );
    summary(
        "all",
        "chain",
        figures(|expansion| expansion.chain),
        false,
        None,
    );
    let mut lines = stdout().lock();
    for ((point, expansion), cpu) in points.iter().zip(found).zip(&medians) {
        writeln!(
            lines,
            "point {} {} {} cpu_ns={cpu} ended={} taken={} steps={} valued={} depth={} same_turn={} chain={} edges={} rejected={} faults={} copies={} refusal={} candidates={} root_candidates={}",
            point.0,
            point.1,
            seat_name(point.2),
            expansion.ended.name(),
            expansion.taken,
            expansion.steps,
            expansion.valued,
            expansion.depth,
            expansion.same_turn,
            expansion.chain,
            expansion.meter.edges,
            expansion.meter.rejected,
            expansion.meter.faults,
            expansion.meter.copies,
            expansion.refusal,
            expansion.candidates,
            expansion.root_candidates,
        )
        .unwrap();
    }
}
