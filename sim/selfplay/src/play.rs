//! One match on two player channels, with its record, costs and failure.
//!
//! The seats answer from one of three sources: one random stream both draw from, a record's
//! commands, or a strategy per seat that the host consults in the seat's place. A schedule
//! can fix who plays first: a referee then answers that question of the opening.

use crate::arena::{Arena, Control, Setup, sha256};
use crate::check::{Checker, printings};
use crate::pool::{Basis, Deck};
use crate::strategy::{Kind, refereed};
use crate::usage::{Tally, Uses};
use alloc::collections::{BTreeMap, BTreeSet, VecDeque};
use core::any::Any;
use core::cmp::Reverse;
use core::panic::AssertUnwindSafe;
use core::slice::Iter;
use core::time::Duration;
use rand::{RngExt as _, SeedableRng as _};
use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::panic::catch_unwind;
use std::time::Instant;
use sve_battle_contract::event::EventDelivery;
use sve_battle_contract::observation::{BattleObservation, Knowledge};
use sve_battle_contract::question::{MainIntent, Question, QuestionShape, QuestionUse};
use sve_battle_contract::{
    Answer, BattleInput, BattleUpdate, Command, HostMessage, ReceiptResult, RequestId, Seat,
    SeatBoard, Submit,
};
use sve_battle_host::{Delivery, LocalSession};
use sve_engine::game::player::{Input, SubmissionKind, Viewer};
use sve_engine::policy::{PolicyFailure, Stop, Strategy, random};

#[cfg(test)]
mod tests;

/// Count-based stops; neither is a wall-clock limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// Submissions allowed in one match.
    pub decisions: usize,
    /// Committed events one submission may produce for a seat.
    pub events: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            decisions: 3_000,
            events: 2_000,
        }
    }
}

/// Whether to exercise the wire contract and check invariants at each stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Validation {
    /// Round-trip host messages through the wire codec and check both seat feeds.
    Full,
    /// Use the host's typed messages directly while enforcing the match limits.
    Skip,
}

/// One submission and the receipt it got.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    /// Seat that submitted.
    pub seat: Seat,
    /// The command as sent.
    pub command: Command,
    /// The host's receipt.
    pub result: ReceiptResult,
}

/// Everything needed to play a match again: setup, who answered and every submission in order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    /// Seed the match was generated from.
    pub seed: u64,
    /// The host's match parameters.
    pub setup: Setup,
    /// The strategies that answered, in seat order; absent when the steps' commands are all
    /// there is to submit again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strategies: Option<[Kind; 2]>,
    /// The seat a schedule has play first: the referee, not the strategy of the seat asked,
    /// answered the opening's first-player question with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_player: Option<Seat>,
    /// A schedule's non-default stops, for standalone replay with the same budget.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits: Option<Limits>,
    /// Every submission, rejected ones included.
    pub steps: Vec<Step>,
}

/// Cost of one submission.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct StepCost {
    /// Time the seat took to answer, in microseconds; zero for a recorded command.
    pub think_micros: u64,
    /// Host time in microseconds: from the submission to the next stable stop, and before it
    /// the time to show a consulted strategy its stop.
    pub engine_micros: u64,
    /// Time to serialize the resulting messages for validation, in microseconds.
    pub encode_micros: u64,
    /// Committed events the submission produced for the seat that saw most.
    pub events: usize,
}

/// A submission with what it was about and how large the board was.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StepContext {
    /// Position of the submission in the record.
    pub step: usize,
    /// Seat that answered.
    pub seat: Seat,
    /// Use of the question.
    pub usage: String,
    /// Kind of the answer.
    pub answer: &'static str,
    /// Card numbers the question and the chosen option name.
    pub cards: Vec<String>,
    /// Cards on both fields.
    pub field: u64,
    /// Cards in both hands.
    pub hand: u64,
    /// Pending occurrences disclosed to the answering seat.
    pub pending: usize,
    /// Cost of the submission.
    pub cost: StepCost,
}

/// Why a match did not reach a rules result.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Failure {
    /// Stable class: `engine_fault`, `host_error`, `invariant`, `no_answer`, `rejected`,
    /// `decision_limit`, `event_limit`, `load`, `strategy`, `panic`, `first_player`, `replay` or `record_end`.
    pub kind: &'static str,
    /// Authority diagnostic or the broken invariant.
    pub detail: String,
    /// The seat whose answer was missing or refused, for `no_answer` and `rejected`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seat: Option<Seat>,
    /// The use of the question that seat was asked.
    #[serde(rename = "use", skip_serializing_if = "Option::is_none")]
    pub usage: Option<QuestionUse>,
    /// Card numbers of the last question and submission.
    pub cards: Vec<String>,
    /// The last submissions before the failure, oldest first.
    pub context: Vec<String>,
    /// Both seats' last complete updates, in seat order.
    pub board: Value,
    /// The authority's pending native question, for a stop the wire could not express.
    pub native: String,
}

/// How a match ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "end", rename_all = "snake_case")]
pub enum End {
    /// The rules ended the game.
    Finished {
        /// Winner; absent for a draw.
        winner: Option<Seat>,
    },
    /// The match stopped for another reason.
    Failed(Failure),
}

/// One played match.
#[derive(Clone, Debug)]
pub struct Match {
    /// Replayable record.
    pub record: Record,
    /// Result or failure.
    pub end: End,
    /// Cost of every submission, in record order, the one that ended the match included;
    /// a submission that panicked inside the host has none.
    pub costs: Vec<StepCost>,
    /// The slowest submissions, slowest first.
    pub slow: Vec<StepContext>,
    /// Card numbers that were publicly visible at some stop.
    pub seen: BTreeSet<String>,
    /// What each card number did, from both seats' event feeds.
    pub uses: BTreeMap<String, Uses>,
    /// Positions of the seats' decks in the deck list, when the decks were listed.
    pub listed: Option<[usize; 2]>,
    /// Turns begun by both seats.
    pub turns: u64,
    /// The seat that played first, once the opening established it.
    pub first_player: Option<Seat>,
    /// SHA-256 of both seats' last updates, the board the match stopped on as each seat saw
    /// it; empty when the match never opened.
    pub board_sha256: String,
}

const SLOW_KEPT: usize = 5;
const CONTEXT_KEPT: usize = 8;
const REJECTIONS_ALLOWED: usize = 3;

enum Source<'record> {
    /// One stream both seats draw from, in the order they are asked.
    Random(Box<ChaCha8Rng>),
    /// A record's commands.
    Recorded(Iter<'record, Step>),
    /// A strategy per seat, in seat order.
    Seats {
        kinds: [Kind; 2],
        seats: [Box<dyn Strategy>; 2],
        first_player: Option<Seat>,
        /// The steps the strategies have to give again when a record is replayed.
        record: Option<Iter<'record, Step>>,
    },
}

impl Source<'_> {
    const fn kinds(&self) -> Option<[Kind; 2]> {
        match self {
            Self::Seats { kinds, .. } => Some(*kinds),
            Self::Random(_) | Self::Recorded(_) => None,
        }
    }

    /// Recorded steps that were not played again yet.
    fn left(&self) -> usize {
        match self {
            Self::Recorded(steps)
            | Self::Seats {
                record: Some(steps),
                ..
            } => steps.len(),
            Self::Random(_) | Self::Seats { record: None, .. } => 0,
        }
    }
}

#[derive(Default)]
struct Progress {
    steps: Vec<Step>,
    costs: Vec<StepCost>,
    slow: Vec<StepContext>,
    seen: BTreeSet<String>,
    tally: Tally,
    context: VecDeque<String>,
    cards: Vec<String>,
    turns: u64,
}

impl Progress {
    fn fail(&self, kind: &'static str, detail: String) -> Box<Failure> {
        Box::new(Failure {
            kind,
            detail,
            seat: None,
            usage: None,
            cards: self.cards.clone(),
            context: self.context.iter().cloned().collect(),
            board: Value::Null,
            native: String::new(),
        })
    }

    fn note_slow(&mut self, context: StepContext) {
        self.slow.push(context);
        self.slow
            .sort_by_key(|step| Reverse(step.cost.engine_micros));
        self.slow.truncate(SLOW_KEPT);
    }

    /// Put a submission on record before the host is given it, so one that never returns is
    /// still the record's last step. `step.result` stands in until the receipt arrives.
    fn note(
        &mut self,
        arena: &Arena,
        update: &BattleUpdate,
        question: &Question,
        step: Step,
        answer: &'static str,
    ) -> StepContext {
        // Every kept update is resolved; an unresolved one only loses these diagnostics.
        let board = update.observation();
        let cards = board
            .map(|board| focus(arena, board, question, Some(&step.command)))
            .unwrap_or_default();
        let context = StepContext {
            step: self.steps.len(),
            seat: step.seat,
            usage: label(&question.usage),
            answer,
            cards: cards.clone(),
            field: board.map_or(0, |board| zone_total(board, true)),
            hand: board.map_or(0, |board| zone_total(board, false)),
            pending: board.map_or(0, |board| board.pending.len()),
            cost: StepCost::default(),
        };
        if self.context.len() == CONTEXT_KEPT {
            self.context.pop_front();
        }
        self.context.push_back(format!(
            "{} {} {} {}",
            label(&step.seat),
            context.usage,
            context.answer,
            cards.join(",")
        ));
        self.cards = cards;
        self.steps.push(step);
        context
    }
}

const fn answer_kind(answer: &Answer) -> &'static str {
    match answer {
        Answer::Select { .. } => "select",
        Answer::Choose { .. } => "choose",
        Answer::Mulligan { .. } => "mulligan",
        Answer::ActionWindow { .. } => "action_window",
        Answer::Quick { .. } => "quick",
        Answer::EvolutionPayment { .. } => "evolution_payment",
        Answer::ResourcePayment { .. } => "resource_payment",
        Answer::Confirm { .. } => "confirm",
        Answer::Integer { .. } => "integer",
        Answer::DiceReroll { .. } => "dice_reroll",
        Answer::Order { .. } => "order",
        Answer::DriveTrigger { .. } => "drive_trigger",
        Answer::Partition { .. } => "partition",
        Answer::Distribute { .. } => "distribute",
    }
}

const fn command_kind(command: &Command) -> &'static str {
    match command {
        Command::Answer { answer, .. } => answer_kind(answer),
        Command::Withdraw { .. } => "withdraw",
        Command::Concede => "concede",
    }
}

pub(crate) fn label<T>(value: &T) -> String
where
    T: Serialize,
{
    serde_json::to_value(value)
        .ok()
        .and_then(|json| json.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// Card numbers the question's processing context and the chosen option name.
fn focus(
    arena: &Arena,
    observation: &BattleObservation,
    question: &Question,
    command: Option<&Command>,
) -> Vec<String> {
    let mut found = BTreeSet::new();
    if let Ok(processing) = serde_json::to_value(&question.processing) {
        printings(&processing, &mut found);
    }
    let mut scan = |value: Result<Value, serde_json::Error>| {
        if let Ok(json) = value {
            printings(&json, &mut found);
        }
    };
    if let Some(Command::Answer { answer, .. }) = command {
        match (&question.shape, answer) {
            (QuestionShape::ActionWindow { intents }, Answer::ActionWindow { intent, .. }) => {
                let handle = intents.iter().find_map(|option| match option {
                    MainIntent::Play { id, source, .. } => (id == intent).then_some(source),
                    MainIntent::Activate { id, holder, .. }
                    | MainIntent::Evolve { id, holder, .. } => (id == intent).then_some(holder),
                    MainIntent::Attack { id, attacker, .. } => (id == intent).then_some(attacker),
                    MainIntent::EndPhase { .. } => None,
                });
                if let Some(object) = handle.and_then(|handle| observation.objects.get(handle)) {
                    scan(serde_json::to_value(&object.card));
                }
            }
            (
                QuestionShape::Quick { options, .. },
                Answer::Quick {
                    option: Some(chosen),
                },
            ) => {
                if let Some(option) = options.iter().find(|option| option.id == *chosen) {
                    scan(serde_json::to_value(&option.source));
                }
            }
            (QuestionShape::Choose { options, .. }, Answer::Choose { chosen }) => {
                for option in options.iter().filter(|option| chosen.contains(&option.id)) {
                    scan(serde_json::to_value(&option.value));
                }
            }
            _ => {}
        }
    }
    found
        .iter()
        .map(|printing| arena.number(printing).to_owned())
        .collect()
}

fn zone_total(observation: &BattleObservation, field: bool) -> u64 {
    observation
        .players
        .iter()
        .map(|player| {
            if field {
                player.zones.field.count.get()
            } else {
                player.zones.hand.count.get()
            }
        })
        .fold(0, u64::saturating_add)
}

/// The authority's own word on a stop no seat can answer; never part of a player message.
fn diagnose(session: &LocalSession) -> String {
    let game = session.game();
    if let Some(fault) = game.referee_fault() {
        return fault.to_string();
    }
    [Viewer::P1, Viewer::P2]
        .into_iter()
        .find_map(|viewer| match game.input(viewer) {
            Input::Question(question) => {
                // The native variant names say which projection is missing; the payload does not.
                let shape = format!("{:?}", question.shape);
                let name: String = shape
                    .chars()
                    .take_while(|letter| !matches!(letter, '{' | '['))
                    .take(80)
                    .collect();
                Some(format!("{:?} {}", question.purpose, name.trim()))
            }
            Input::Waiting(_) | Input::Finished { .. } | Input::EngineFault => None,
        })
        .unwrap_or_else(|| "no native question".into())
}

/// The native question nobody could be asked, cut to a readable length.
fn native_question(session: &LocalSession) -> String {
    [Viewer::P1, Viewer::P2]
        .into_iter()
        .find_map(|viewer| match session.game().input(viewer) {
            Input::Question(question) => {
                Some(format!("{question:?}").chars().take(6_000).collect())
            }
            Input::Waiting(_) | Input::Finished { .. } | Input::EngineFault => None,
        })
        .unwrap_or_default()
}

struct Table<'arena> {
    arena: &'arena Arena,
    session: LocalSession,
    checker: Option<Checker>,
    /// Each seat's latest update, its board resolved whole.
    latest: [Option<BattleUpdate>; 2],
    boards: [SeatBoard; 2],
    limits: Limits,
}

struct Absorbed {
    receipt: Option<ReceiptResult>,
    events: usize,
    encode_micros: u64,
    /// The first message that ended the match; what came before it is still counted.
    failure: Option<Box<Failure>>,
}

fn whole_micros(time: Duration) -> u64 {
    u64::try_from(time.as_micros()).unwrap_or(u64::MAX)
}

fn micros(start: Instant) -> u64 {
    whole_micros(start.elapsed())
}

fn open_question(latest: &[Option<BattleUpdate>; 2]) -> Option<(Seat, &BattleUpdate, &Question)> {
    latest
        .iter()
        .flatten()
        .find_map(|update| match &update.input {
            BattleInput::Question { question } => Some((update.viewer, update, &**question)),
            BattleInput::Waiting { .. }
            | BattleInput::Finished { .. }
            | BattleInput::EngineFault { .. } => None,
        })
}

/// A seat's strategy as the table consults it. Its command goes on record the moment it is
/// handed over, and the instants around it tell the seat's time from the host's.
struct Asked<'table> {
    strategy: &'table mut dyn Strategy,
    arena: &'table Arena,
    seat: Seat,
    update: &'table BattleUpdate,
    question: &'table Question,
    progress: &'table mut Progress,
    /// The command as noted, with when the strategy was asked, replied and got the stop back.
    noted: Option<(StepContext, [Instant; 3])>,
    /// Time the strategy took to hear the result.
    told: Duration,
}

impl Strategy for Asked<'_> {
    fn viewer(&self) -> Viewer {
        self.strategy.viewer()
    }

    fn answer(&mut self, stop: &Stop<'_>) -> Result<Command, PolicyFailure> {
        let asked = Instant::now();
        let command = self.strategy.answer(stop)?;
        let replied = Instant::now();
        let given = Step {
            seat: self.seat,
            command: command.clone(),
            result: ReceiptResult::Applied,
        };
        let kind = command_kind(&command);
        let context = self
            .progress
            .note(self.arena, self.update, self.question, given, kind);
        self.noted = Some((context, [asked, replied, Instant::now()]));
        Ok(command)
    }

    fn submitted(&mut self, command: &Command, result: SubmissionKind) {
        let start = Instant::now();
        self.strategy.submitted(command, result);
        self.told = start.elapsed();
    }
}

impl Table<'_> {
    /// Take in what the host sent and keep each seat's newest update.
    fn absorb(&mut self, deliveries: &[Delivery], progress: &mut Progress) -> Absorbed {
        let mut absorbed = Absorbed {
            receipt: None,
            events: 0,
            encode_micros: 0,
            failure: None,
        };
        for delivery in deliveries {
            if let Err(failure) = self.take(delivery, progress, &mut absorbed) {
                absorbed.failure = Some(failure);
                break;
            }
        }
        absorbed
    }

    fn take(
        &mut self,
        delivery: &Delivery,
        progress: &mut Progress,
        absorbed: &mut Absorbed,
    ) -> Result<(), Box<Failure>> {
        if self.checker.is_some() {
            let start = Instant::now();
            let text = serde_json::to_string(&delivery.message)
                .map_err(|error| progress.fail("invariant", format!("unserializable: {error}")))?;
            absorbed.encode_micros = absorbed.encode_micros.saturating_add(micros(start));
            if sve_battle_contract::decode::<HostMessage>(&text)
                .ok()
                .as_ref()
                != Some(&delivery.message)
            {
                return Err(progress.fail(
                    "invariant",
                    "wire_round_trip: the contract does not decode what the host sent".into(),
                ));
            }
        }
        let received = match &delivery.message {
            HostMessage::Ready(_) => return Ok(()),
            HostMessage::Receipt(receipt) => {
                absorbed.receipt = Some(receipt.result());
                return Ok(());
            }
            HostMessage::HostError(error) => {
                return Err(progress.fail(
                    "host_error",
                    format!("{}: {}", label(&error.reason), diagnose(&self.session)),
                ));
            }
            HostMessage::Update(update) => update,
        };
        // The table keeps every board whole, as the seat's client rebuilds it.
        let board = match delivery.seat {
            Seat::P1 => self.boards.first_mut(),
            Seat::P2 => self.boards.last_mut(),
        };
        let update = board
            .ok_or_else(|| progress.fail("invariant", "board: no seat".into()))?
            .resolve(received)
            .map_err(|mismatch| progress.fail("invariant", format!("board: {mismatch}")))?;
        if let Some(checker) = &mut self.checker {
            let json = serde_json::to_value(&update)
                .map_err(|error| progress.fail("invariant", format!("unserializable: {error}")))?;
            checker.update(&update, &json).map_err(|broken| {
                progress.fail("invariant", format!("{}: {}", broken.name, broken.detail))
            })?;
        }
        let Some(observation) = update.observation() else {
            return Err(progress.fail("invariant", "board: not resolved".into()));
        };
        let events = match &update.events {
            EventDelivery::Available { batches, .. } => {
                batches.iter().map(|batch| batch.events.len()).sum()
            }
            EventDelivery::Unavailable { .. } => 0,
        };
        absorbed.events = absorbed.events.max(events);
        progress.tally.update(update.viewer, &update.events);
        progress.seen.extend(
            observation
                .objects
                .values()
                .filter(|object| object.knowledge == Knowledge::Public)
                .map(|object| self.arena.number(&object.card.printing_id).to_owned()),
        );
        progress.turns = observation
            .turn
            .elapsed_turns
            .iter()
            .map(|turns| turns.get())
            .fold(0, u64::saturating_add);
        let slot = match delivery.seat {
            Seat::P1 => self.latest.first_mut(),
            Seat::P2 => self.latest.last_mut(),
        };
        if let Some(slot) = slot {
            *slot = Some(update);
        }
        Ok(())
    }

    #[expect(
        clippy::too_many_lines,
        reason = "The match loop reads top to bottom: absorb, check, ask, answer, submit."
    )]
    fn run(
        &mut self,
        source: &mut Source<'_>,
        progress: &mut Progress,
    ) -> Result<Option<Seat>, Box<Failure>> {
        let mut deliveries = self.session.start();
        let mut rejections = 0_usize;
        // The submission in flight and, in a replay, the step its record states.
        let mut pending: Option<(StepContext, Option<&Step>)> = None;
        loop {
            let mut absorbed = self.absorb(&deliveries, progress);
            if let Some((mut context, recorded)) = pending.take() {
                // The cost and receipt of a submission are kept even when it ended the match.
                context.cost.encode_micros = absorbed.encode_micros;
                context.cost.events = absorbed.events;
                let (number, events) = (context.step, context.cost.events);
                progress.costs.push(context.cost);
                progress.note_slow(context);
                if let (Some(result), Some(step)) = (absorbed.receipt, progress.steps.last_mut()) {
                    step.result = result;
                }
                // A strategy that gives another submission has left the recorded match; what
                // the host made of it says nothing about the record.
                if let Some(stated) = recorded
                    && progress.steps.last().is_none_or(|given| {
                        (given.seat, &given.command) != (stated.seat, &stated.command)
                    })
                {
                    return Err(progress.fail(
                        "replay",
                        format!("step {number} is not the submission the record states"),
                    ));
                }
                if let Some(failure) = absorbed.failure.take() {
                    return Err(failure);
                }
                let result = absorbed.receipt.ok_or_else(|| {
                    progress.fail("invariant", "receipt: a submission got no receipt".into())
                })?;
                if let Some(stated) = recorded
                    && stated.result != result
                {
                    return Err(progress.fail(
                        "replay",
                        format!(
                            "step {number} got {} where the record says {}",
                            label(&result),
                            label(&stated.result)
                        ),
                    ));
                }
                rejections = if result == ReceiptResult::Rejected {
                    rejections.saturating_add(1)
                } else {
                    0
                };
                if events > self.limits.events {
                    return Err(progress.fail(
                        "event_limit",
                        format!("one submission produced {events} events"),
                    ));
                }
                if rejections > REJECTIONS_ALLOWED {
                    let mut failure = progress.fail(
                        "rejected",
                        "the host refused answers inside the question's stated domain".into(),
                    );
                    failure.seat = progress.steps.last().map(|step| step.seat);
                    // A refused answer leaves its question open.
                    failure.usage = open_question(&self.latest)
                        .filter(|(seat, ..)| failure.seat == Some(*seat))
                        .map(|(.., question)| question.usage);
                    return Err(failure);
                }
            }
            if let Some(failure) = absorbed.failure {
                return Err(failure);
            }
            if let Some(checker) = &mut self.checker {
                checker.stop(&self.latest).map_err(|broken| {
                    progress.fail("invariant", format!("{}: {}", broken.name, broken.detail))
                })?;
                checker.settle(&self.latest);
            }
            let Some((seat, update, question)) = open_question(&self.latest) else {
                return match self
                    .latest
                    .iter()
                    .flatten()
                    .map(|update| &update.input)
                    .next()
                {
                    Some(BattleInput::Finished { .. }) if source.left() > 0 => {
                        Err(progress.fail("replay", "the match ends before the record does".into()))
                    }
                    Some(BattleInput::Finished { winner, .. }) => Ok(*winner),
                    Some(BattleInput::EngineFault { .. }) => {
                        Err(progress.fail("engine_fault", diagnose(&self.session)))
                    }
                    Some(BattleInput::Question { .. } | BattleInput::Waiting { .. }) | None => {
                        Err(progress.fail("invariant", "routing: no seat can answer".into()))
                    }
                };
            };
            let number = progress.steps.len();
            if number >= self.limits.decisions {
                return Err(progress.fail(
                    "decision_limit",
                    format!("no result after {number} submissions"),
                ));
            }
            let request_id = RequestId::new(format!("r{number}"));
            let unanswered = |so_far: &mut Progress, reason: &str| {
                so_far.cards = update
                    .observation()
                    .map(|board| focus(self.arena, board, question, None))
                    .unwrap_or_default();
                let mut failure = so_far.fail(
                    "no_answer",
                    format!(
                        "{} has no answer in its stated domain ({reason})",
                        label(&question.usage)
                    ),
                );
                failure.seat = Some(seat);
                failure.usage = Some(question.usage);
                failure
            };
            // Where the recorded match stopped without submitting: not a divergence.
            let record_end = |so_far: &Progress| {
                so_far.fail(
                    "record_end",
                    format!(
                        "the record has no answer for this {}",
                        label(&question.usage)
                    ),
                )
            };
            pending = Some(match source {
                Source::Random(rng) => {
                    let asked = Instant::now();
                    let command = random::command(question, rng).map_err(|missing| {
                        let proven = missing == PolicyFailure::NoSolution;
                        let reason = if proven {
                            "proven"
                        } else {
                            "not found by sampling"
                        };
                        unanswered(progress, reason)
                    })?;
                    let think_micros = micros(asked);
                    let step = Step {
                        seat,
                        command: command.clone(),
                        result: ReceiptResult::Applied,
                    };
                    let kind = command_kind(&command);
                    let mut context = progress.note(self.arena, update, question, step, kind);
                    let submit = Submit {
                        request_id,
                        command,
                    };
                    let start = Instant::now();
                    deliveries = self.session.submit(seat, &submit);
                    context.cost.engine_micros = micros(start);
                    context.cost.think_micros = think_micros;
                    (context, None)
                }
                Source::Recorded(steps) => {
                    let step = steps.next().ok_or_else(|| record_end(progress))?;
                    let command = step.command.clone();
                    let kind = command_kind(&command);
                    let mut context =
                        progress.note(self.arena, update, question, step.clone(), kind);
                    let submit = Submit {
                        request_id,
                        command,
                    };
                    let start = Instant::now();
                    deliveries = self.session.submit(step.seat, &submit);
                    context.cost.engine_micros = micros(start);
                    (context, Some(step))
                }
                Source::Seats { seats, record, .. } => {
                    let recorded = match record {
                        Some(steps) => Some(steps.next().ok_or_else(|| record_end(progress))?),
                        None => None,
                    };
                    let [first, second] = seats;
                    let mut strategy = Asked {
                        strategy: match seat {
                            Seat::P1 => &mut **first,
                            Seat::P2 => &mut **second,
                        },
                        arena: self.arena,
                        seat,
                        update,
                        question,
                        progress: &mut *progress,
                        noted: None,
                        told: Duration::ZERO,
                    };
                    let start = Instant::now();
                    let consulted = self.session.consult(seat, request_id, &mut strategy);
                    let end = Instant::now();
                    let Asked { noted, told, .. } = strategy;
                    deliveries = consulted
                        .map_err(|failure| {
                            if recorded.is_some() {
                                progress.fail(
                                    "replay",
                                    format!("step {number} has a recorded submission but the strategy gave no answer ({failure})"),
                                )
                            } else {
                                unanswered(progress, &failure.to_string())
                            }
                        })?
                        .deliveries;
                    let Some((mut context, [asked, replied, handed])) = noted else {
                        // The host refused to ask the seat it shows a question, or has stopped.
                        let refused = self.absorb(&deliveries, progress).failure;
                        return Err(refused.unwrap_or_else(|| {
                            progress.fail(
                                "invariant",
                                "routing: the host did not ask the seat it shows a question".into(),
                            )
                        }));
                    };
                    context.cost.think_micros =
                        whole_micros(replied.duration_since(asked).saturating_add(told));
                    context.cost.engine_micros = whole_micros(
                        asked
                            .duration_since(start)
                            .saturating_add(end.duration_since(handed))
                            .saturating_sub(told),
                    );
                    (context, recorded)
                }
            });
        }
    }
}

fn panic_message(payload: &(dyn Any + Send)) -> String {
    payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied())
        .unwrap_or("unknown panic payload")
        .to_owned()
}

// A host panic during setup belongs to this match even before it has any decisions to report.
fn prepare_match<T>(
    refusal: &'static str,
    factory: impl FnOnce() -> Result<T, String>,
) -> Result<T, Box<Failure>> {
    let (kind, detail) = match catch_unwind(AssertUnwindSafe(factory)) {
        Ok(Ok(value)) => return Ok(value),
        Ok(Err(detail)) => (refusal, detail),
        Err(payload) => ("panic", panic_message(payload.as_ref())),
    };
    Err(Progress::default().fail(kind, detail))
}

fn finish(
    arena: &Arena,
    seed: u64,
    setup: Setup,
    strategies: Option<[Kind; 2]>,
    progress: Progress,
    end: End,
) -> Match {
    let mut uses = BTreeMap::<String, Uses>::new();
    for (printing, counted) in progress.tally.merged() {
        uses.entry(arena.number(&printing).to_owned())
            .or_default()
            .add(&counted);
    }
    Match {
        record: Record {
            seed,
            setup,
            strategies,
            first_player: None,
            limits: None,
            steps: progress.steps,
        },
        end,
        costs: progress.costs,
        slow: progress.slow,
        seen: progress.seen,
        uses,
        listed: None,
        turns: progress.turns,
        first_player: None,
        board_sha256: String::new(),
    }
}

fn drive(
    arena: &Arena,
    seed: u64,
    setup: Setup,
    mut source: Source<'_>,
    limits: Limits,
    validation: Validation,
) -> Match {
    let mut progress = Progress::default();
    let strategies = source.kinds();
    let session = match prepare_match("load", || (arena.open)(&setup)) {
        Ok(session) => session,
        Err(failure) => {
            return finish(
                arena,
                seed,
                setup,
                strategies,
                progress,
                End::Failed(*failure),
            );
        }
    };
    let checker = (validation == Validation::Full).then(|| {
        let decks = setup.decks.each_ref().map(|deck| {
            deck.main
                .iter()
                .chain(&deck.evolve)
                .map(|reference| arena.printings.get(reference).unwrap_or(reference).clone())
                .collect()
        });
        Checker::new(&decks)
    });
    let mut table = Table {
        arena,
        session,
        checker,
        latest: [None, None],
        boards: [SeatBoard::new(), SeatBoard::new()],
        limits,
    };
    let result = catch_unwind(AssertUnwindSafe(|| table.run(&mut source, &mut progress)));
    let failed = |mut failure: Box<Failure>| {
        failure.board = serde_json::to_value(&table.latest).unwrap_or_default();
        if failure.kind == "host_error" {
            failure.native = native_question(&table.session);
        }
        End::Failed(*failure)
    };
    let first_player = table
        .latest
        .iter()
        .flatten()
        .find_map(|update| update.observation()?.turn.first_player);
    let wrong_first = matches!(
        source,
        Source::Seats { first_player: Some(scheduled), .. } if Some(scheduled) != first_player
    );
    let end = match result {
        Ok(Ok(_)) if wrong_first => failed(progress.fail(
            "first_player",
            "the opening did not seat the scheduled first player".into(),
        )),
        Ok(Ok(winner)) => End::Finished { winner },
        Ok(Err(failure)) => failed(failure),
        Err(payload) => failed(progress.fail("panic", panic_message(payload.as_ref()))),
    };
    let mut played = finish(arena, seed, setup, strategies, progress, end);
    played.first_player = first_player;
    played.board_sha256 = serde_json::to_string(&table.latest)
        .map(|board| sha256(&board))
        .unwrap_or_default();
    played
}

fn seated(seed: u64, decks: [Deck; 2], rng: &mut ChaCha8Rng) -> Setup {
    Setup {
        decks,
        first_chooser: if rng.random() { Seat::P1 } else { Seat::P2 },
        seed: seed.to_string(),
        control: [Control::Player, Control::Player],
        max_submissions: 0,
    }
}

/// The setup a seed names: two random legal decks and the first chooser.
fn setup(arena: &Arena, seed: u64, rng: &mut ChaCha8Rng, singles: bool) -> Option<Setup> {
    let copies = |source: &mut ChaCha8Rng| {
        let drawn = [1_usize, 1, 2, 3]
            .get(source.random_range(0..4_usize))
            .copied()
            .unwrap_or(1);
        if singles { 1 } else { drawn }
    };
    let first = copies(rng);
    let second = copies(rng);
    let decks = [
        arena.pools.deck(first, rng)?,
        arena.pools.deck(second, rng)?,
    ];
    Some(seated(seed, decks, rng))
}

/// Play the match a seed names: listed decks drawn by weight when the arena has a list,
/// otherwise random decks.
#[must_use]
pub fn play(arena: &Arena, seed: u64, limits: Limits) -> Match {
    play_with_validation(arena, seed, limits, Validation::Full)
}

pub(crate) fn play_with_validation(
    arena: &Arena,
    seed: u64,
    limits: Limits,
    validation: Validation,
) -> Match {
    let Some(lineup) = &arena.lineup else {
        return play_random(arena, seed, limits, validation);
    };
    let mut rng = ChaCha8Rng::seed_from_u64(seed);
    let drawn = lineup.draw(&mut rng).zip(lineup.draw(&mut rng));
    let Some(((first, first_deck), (second, second_deck))) = drawn else {
        return no_decks(arena, seed, "no admitted listed deck");
    };
    let setup = seated(seed, [first_deck, second_deck], &mut rng);
    let mut played = drive(
        arena,
        seed,
        setup,
        Source::Random(Box::new(rng)),
        limits,
        validation,
    );
    played.listed = Some([first, second]);
    played
}

/// Random decks; ones with several copies that a printed construction restriction refuses
/// are rebuilt with one copy per name.
fn play_random(arena: &Arena, seed: u64, limits: Limits, validation: Validation) -> Match {
    let mut last = None;
    for singles in [false, true] {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        let Some(setup) = setup(arena, seed, &mut rng, singles) else {
            break;
        };
        let played = drive(
            arena,
            seed,
            setup,
            Source::Random(Box::new(rng)),
            limits,
            validation,
        );
        let refused = matches!(&played.end, End::Failed(failure) if failure.kind == "load" && failure.detail == "match");
        last = Some(played);
        if !refused {
            break;
        }
    }
    last.unwrap_or_else(|| no_decks(arena, seed, "no construction pool"))
}

fn no_decks(arena: &Arena, seed: u64, reason: &str) -> Match {
    let empty = Deck {
        construction: Basis::Class(String::new()),
        main: Vec::new(),
        evolve: Vec::new(),
    };
    let setup = Setup {
        decks: [empty.clone(), empty],
        first_chooser: Seat::P1,
        seed: seed.to_string(),
        control: [Control::Player, Control::Player],
        max_submissions: 0,
    };
    let progress = Progress::default();
    let failure = progress.fail("load", reason.into());
    finish(arena, seed, setup, None, progress, End::Failed(*failure))
}

/// Play a stated setup: the caller fixes the decks, the first chooser and the engine seed,
/// and `seed` draws only the answers.
#[must_use]
pub fn play_setup(arena: &Arena, seed: u64, setup: Setup, limits: Limits) -> Match {
    play_setup_with_validation(arena, seed, setup, limits, Validation::Full)
}

/// Play a stated setup with the selected validation mode.
#[must_use]
pub fn play_setup_with_validation(
    arena: &Arena,
    seed: u64,
    setup: Setup,
    limits: Limits,
    validation: Validation,
) -> Match {
    let answers = ChaCha8Rng::seed_from_u64(seed);
    drive(
        arena,
        seed,
        setup,
        Source::Random(Box::new(answers)),
        limits,
        validation,
    )
}

/// Both seats' strategies. A kind that supposes hidden cards assumes the two decks of the
/// setup, as in a room where deck lists are open: which cards, never where they lie.
fn seated_strategies(
    arena: &Arena,
    setup: &Setup,
    kinds: [Kind; 2],
    seed: u64,
) -> Result<[Box<dyn Strategy>; 2], Box<Failure>> {
    let assumed = if kinds.iter().any(|kind| kind.supposes()) {
        Some(prepare_match("strategy", || {
            let assume = arena.assume.as_ref().ok_or("this arena assumes no decks")?;
            assume(&setup.decks)
        })?)
    } else {
        None
    };
    let [first, second] = kinds;
    Ok([
        first.seat_assuming(Seat::P1, seed, assumed.clone()),
        second.seat_assuming(Seat::P2, seed, assumed),
    ])
}

fn drive_seats(
    arena: &Arena,
    seed: u64,
    setup: Setup,
    kinds: [Kind; 2],
    first_player: Option<Seat>,
    record: Option<Iter<'_, Step>>,
    limits: Limits,
) -> Match {
    let mut played = match seated_strategies(arena, &setup, kinds, seed) {
        Ok(seats) => {
            let seats = match first_player {
                Some(first) => seats.map(|seat| refereed(seat, first)),
                None => seats,
            };
            let source = Source::Seats {
                kinds,
                seats,
                first_player,
                record,
            };
            drive(arena, seed, setup, source, limits, Validation::Full)
        }
        Err(failure) => finish(
            arena,
            seed,
            setup,
            Some(kinds),
            Progress::default(),
            End::Failed(*failure),
        ),
    };
    played.record.first_player = first_player;
    played
}

/// Play a stated setup with a strategy at each seat, in seat order.
///
/// The host consults a seat's strategy in that seat's place, so it is shown that seat's stops
/// only. `seed` names the match: a strategy that draws is seeded from a digest of it, and the
/// setup's own seed is the engine's.
#[must_use]
pub fn play_seats(
    arena: &Arena,
    seed: u64,
    setup: Setup,
    kinds: [Kind; 2],
    limits: Limits,
) -> Match {
    drive_seats(arena, seed, setup, kinds, None, None, limits)
}

/// Play a stated setup with a strategy at each seat and the first player a schedule fixed.
///
/// As [`play_seats`], except that a referee answers the opening's first-player question with
/// `first`; the strategy of the seat asked never sees that question. The record names
/// `first`, and the match states who did play first.
#[must_use]
pub fn play_refereed(
    arena: &Arena,
    seed: u64,
    setup: Setup,
    kinds: [Kind; 2],
    first: Seat,
    limits: Limits,
) -> Match {
    let mut played = drive_seats(arena, seed, setup, kinds, Some(first), None, limits);
    played.record.limits = (limits != Limits::default()).then_some(limits);
    played
}

/// Play a record again; any receipt that differs is a `replay` failure.
///
/// Recorded commands are submitted again. A record that names its strategies has fresh ones
/// answer instead, with the referee when it names a first player: a different seat or
/// command, or no answer to a recorded step, is a `replay` failure.
#[must_use]
pub fn replay(arena: &Arena, record: &Record, limits: Limits) -> Match {
    let steps = record.steps.iter();
    let setup = record.setup.clone();
    let mut played = match record.strategies {
        Some(kinds) => drive_seats(
            arena,
            record.seed,
            setup,
            kinds,
            record.first_player,
            Some(steps),
            limits,
        ),
        None => drive(
            arena,
            record.seed,
            setup,
            Source::Recorded(steps),
            limits,
            Validation::Full,
        ),
    };
    played.record.limits = record.limits;
    played
}

/// Replay a match and report a difference in submissions, receipts, outcome or final board.
/// Returns `None` when they agree.
#[must_use]
pub fn diverged(arena: &Arena, played: &Match, limits: Limits) -> Option<String> {
    let replayed = replay(arena, &played.record, limits);
    if replayed.end != played.end {
        return Some(match replayed.end {
            End::Failed(failure) => format!("{}: {}", failure.kind, failure.detail),
            End::Finished { .. } => "the replay has another result".into(),
        });
    }
    if matches!(played.end, End::Failed(_)) {
        // A failure can stop the host before the record is exhausted or its last receipt is checked.
        let matched = replayed
            .record
            .steps
            .iter()
            .zip(&played.record.steps)
            .take_while(|(actual, recorded)| actual.result == recorded.result)
            .count();
        if matched < played.record.steps.len() {
            return Some(format!(
                "the replay did not reproduce recorded step {matched}"
            ));
        }
    }
    (replayed.board_sha256 != played.board_sha256)
        .then(|| "the replay stops on another board".into())
}
