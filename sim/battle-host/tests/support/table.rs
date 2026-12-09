//! The published synthetic match and the table strategies are consulted at.

#![allow(
    dead_code,
    clippy::unwrap_used,
    reason = "Each test binary uses a different part; a malformed synthetic fixture fails the test."
)]

use super::fixture;
use serde_json::{Value, json};
use sve_battle_contract::question::Question;
use sve_battle_contract::{
    BattleInput, BattleUpdate, Command, HostMessage, ReceiptResult, RequestId, Seat,
};
use sve_battle_host::load::PreparedBattle;
use sve_battle_host::{Delivery, LocalSession};
use sve_engine::game::player::observation::Observation;
use sve_engine::game::player::{
    Answer, Hypothesis, QuestionShape, SpeculationError, SubmissionKind, Viewer,
};
use sve_engine::policy::{
    Choice, Lookahead, Meter, PolicyFailure, Speculation, Standing, Stop, Strategy, Thought,
    candidates,
};

pub(crate) fn published() -> (Value, String) {
    serde_json::from_str(include_str!("../fixtures/published-battle.json")).unwrap()
}

/// The synthetic export with its second card given an empty program, so a deck can hold a
/// printing the other deck does not.
pub(crate) fn prepared() -> PreparedBattle {
    let (mut document, programs) = published();
    let mut programs: Value = serde_json::from_str(&programs).unwrap();
    let text = |pointer: &str| {
        let found = document.pointer(pointer).and_then(Value::as_str);
        found.unwrap().to_owned()
    };
    let card = text("/printings/1/card_id");
    let face = text("/printings/1/faces/0/face_id");
    let entries = programs.get_mut("entries").and_then(Value::as_array_mut);
    entries.unwrap().push(json!({
        "id":"plain","dsl_version":"1.0",
        "ast":{"card_id":card,"scope":"shared","faces":{(face):{"abilities":[]}}}
    }));
    let printings = programs.get_mut("printings").and_then(Value::as_object_mut);
    printings
        .unwrap()
        .insert(card, json!({"representative":"test-t-unused","tokens":[]}));
    let programs = programs.to_string();
    *document.pointer_mut("/identity/programs/sha256").unwrap() =
        json!(fixture::hex(programs.as_bytes()));
    PreparedBattle::new(&document.to_string(), &programs).unwrap()
}

pub(crate) fn setup(decks: [&str; 2], seed: &str, control: [&str; 2]) -> Value {
    let deck = |card: &str| {
        json!({"construction":{"kind":"class","value":"ニュートラル"},
            "main":vec![card; 8],"evolve":[]})
    };
    json!({"decks":decks.map(deck),"first_chooser":"p1","seed":seed,"control":control,
        "max_submissions":10_u8})
}

pub(crate) fn open(decks: [&str; 2], seed: &str) -> LocalSession {
    let setup = setup(decks, seed, ["player", "player"]);
    prepared().open(&setup.to_string()).unwrap()
}

pub(crate) type Latest = [Option<BattleUpdate>; 2];

pub(crate) fn absorb(deliveries: &[Delivery], latest: &mut Latest) {
    for delivery in deliveries {
        if let HostMessage::Update(update) = &delivery.message {
            let [first, second] = latest;
            let slot = if delivery.seat == Seat::P1 {
                first
            } else {
                second
            };
            *slot = Some(fixture::resolved(slot.as_ref(), update));
        }
    }
}

pub(crate) fn asked(latest: &Latest) -> Option<(Seat, &Question)> {
    latest
        .iter()
        .flatten()
        .find_map(|update| match &update.input {
            BattleInput::Question { question } => Some((update.viewer, &**question)),
            BattleInput::Waiting { .. }
            | BattleInput::Finished { .. }
            | BattleInput::EngineFault { .. } => None,
        })
}

pub(crate) fn receipt(deliveries: &[Delivery]) -> Option<ReceiptResult> {
    deliveries
        .iter()
        .find_map(|delivery| match &delivery.message {
            HostMessage::Receipt(receipt) => Some(receipt.result()),
            HostMessage::Ready(_) | HostMessage::Update(_) | HostMessage::HostError(_) => None,
        })
}

/// Kinds of the events the answering seat was told, in order: what its answer did.
pub(crate) fn caused(seat: Seat, deliveries: &[Delivery]) -> String {
    let kinds: Vec<String> = deliveries
        .iter()
        .filter(|delivery| delivery.seat == seat)
        .filter_map(|delivery| serde_json::to_value(&delivery.message).ok())
        .flat_map(|message| {
            let batches = message.pointer("/events/batches").and_then(Value::as_array);
            batches.cloned().unwrap_or_default()
        })
        .flat_map(|batch| {
            let events = batch.get("events").and_then(Value::as_array);
            events.cloned().unwrap_or_default()
        })
        .filter_map(|event| {
            let kind = event.pointer("/body/kind").and_then(Value::as_str);
            kind.map(str::to_owned)
        })
        .collect();
    kinds.join(" ")
}

/// Consult the seats' strategies until nobody is asked. Every step is stated as a Worker
/// could read it from the host's messages, then the winner.
pub(crate) fn play(
    session: &mut LocalSession,
    seats: &mut [&mut dyn Strategy; 2],
) -> (Vec<Value>, Value) {
    let mut latest = [None, None];
    absorb(&session.start(), &mut latest);
    let mut steps = Vec::new();
    while let Some((seat, question)) = asked(&latest) {
        assert!(steps.len() < 1_000, "the synthetic match must end");
        let (id, usage) = (question.id.clone(), question.usage);
        let [first, second] = seats;
        let strategy = if seat == Seat::P1 { first } else { second };
        let request = RequestId::new(format!("r{}", steps.len()));
        let consulted = session.consult(seat, request, &mut **strategy).unwrap();
        steps.push(json!({"seat": seat, "question": id, "use": usage,
            "sent": consulted.sent, "result": receipt(&consulted.deliveries),
            "events": caused(seat, &consulted.deliveries)}));
        absorb(&consulted.deliveries, &mut latest);
    }
    let winner = latest
        .iter()
        .flatten()
        .find_map(|update| match &update.input {
            BattleInput::Finished { winner, .. } => Some(json!(winner)),
            BattleInput::Question { .. }
            | BattleInput::Waiting { .. }
            | BattleInput::EngineFault { .. } => None,
        });
    (steps, winner.unwrap())
}

/// Answers through `inner` and keeps everything it was shown and told.
pub(crate) struct Watched<S> {
    pub(crate) inner: S,
    pub(crate) shown: Vec<String>,
    pub(crate) told: Vec<SubmissionKind>,
}

impl<S> Watched<S> {
    pub(crate) const fn new(inner: S) -> Self {
        Self {
            inner,
            shown: Vec::new(),
            told: Vec::new(),
        }
    }
}

impl<S> Strategy for Watched<S>
where
    S: Strategy,
{
    fn viewer(&self) -> Viewer {
        self.inner.viewer()
    }

    fn answer(&mut self, stop: &Stop<'_>) -> Result<Command, PolicyFailure> {
        self.shown.push(format!("{stop:#?}"));
        self.inner.answer(stop)
    }

    fn submitted(&mut self, command: &Command, result: SubmissionKind) {
        self.told.push(result);
        self.inner.submitted(command, result);
    }
}

/// Never plays a card, so nothing it holds is ever shown to the other seat.
pub(crate) struct Passive;

impl Strategy for Passive {
    fn viewer(&self) -> Viewer {
        Viewer::P2
    }

    fn answer(&mut self, stop: &Stop<'_>) -> Result<Command, PolicyFailure> {
        Ok(Command::Answer {
            question_id: stop.wire().id.clone(),
            answer: fixture::passive(stop.wire()),
        })
    }

    fn submitted(&mut self, _command: &Command, _result: SubmissionKind) {}
}

/// A value that differs whenever anything a seat is shown of a supposed game differs.
pub(crate) fn everything_shown(observation: &Observation) -> i64 {
    let digest = fixture::hex(format!("{observation:?}").as_bytes());
    i64::from_str_radix(digest.get(..15).unwrap(), 16).unwrap()
}

/// Everything a seat can learn of one supposed game: for each answer listed, what its step
/// did, what the game then waits for and what the seat is shown, as a digest; then the count
/// of what the steps spent.
pub(crate) type Survey = (Vec<String>, Meter);

/// Take each of the first `limit` answers one step in the game `root` supposes at `stop`.
///
/// Failures say what differs and never print a board: a board's text holds card names.
pub(crate) fn survey(stop: &Stop<'_>, root: &Speculation, limit: usize) -> Survey {
    let asked = Standing::Asked {
        actor: stop.observation().viewer,
        question: stop.question().clone(),
    };
    let same_question = root.standing() == asked;
    assert!(same_question, "the supposed game asks something else");
    // The supposed game shows its seat the board the real one does.
    let same_board = |game: &Speculation| game.observation().as_ref() == Some(stop.observation());
    assert!(same_board(root), "the supposed game shows another board");
    let listed = candidates(stop.question(), limit).unwrap();
    let same_answers = root.candidates(limit).unwrap() == listed;
    assert!(same_answers, "the supposed game lists other answers");
    let debug = format!("{root:?}");
    assert!(
        !debug.contains("Game {") && !debug.contains("vobj:"),
        "the supposed game's debug output included a game or object handle"
    );
    let mut spent = Meter::new(0);
    let untaken = listed
        .choices
        .iter()
        .all(|choice| root.step(choice, &mut spent).is_none());
    assert!(
        untaken && spent == Meter::new(0),
        "a spent budget took a step"
    );
    let mut meter = Meter::new(5_000);
    // No question takes an empty name: the rules refuse it, and a refusal is not a decision.
    let mut refusing = root.branch(&mut meter);
    let unnamed = Choice::Decision(Answer::DeclareName(String::new()));
    let refused = refusing.advance(&unnamed, &mut meter) == Some(SubmissionKind::Rejected);
    assert!(
        refused && refusing.standing() == asked,
        "a refused answer moved the game"
    );
    assert_eq!(
        (meter.edges, meter.rejected),
        (0, 1),
        "a refusal counts as no decision"
    );
    let outcomes = listed
        .choices
        .iter()
        .map(|choice| {
            let taken = root.step(choice, &mut meter).unwrap();
            let standing = taken.after.standing();
            if matches!(standing, Standing::Finished { .. }) {
                let over = taken.after.candidates(limit).unwrap().choices.is_empty()
                    && taken.after.step(choice, &mut meter).is_none();
                assert!(over, "a finished game still takes answers");
            }
            let reached = format!(
                "{:?} {} {} {standing:?} {:?}",
                taken.kind,
                taken.settled,
                taken.returned,
                taken.after.observation()
            );
            fixture::hex(reached.as_bytes())
        })
        .collect();
    // Stepping branches leaves the game they branched from where it was.
    assert!(same_board(root), "a step moved the game it branched from");
    (outcomes, meter)
}

/// Answers through a one-step seat. Keeps what every stop showed it, what its think found
/// there, and a survey of the same stop taken apart from the think.
pub(crate) struct Thinking {
    pub(crate) inner: Lookahead,
    hypothesis: Hypothesis,
    /// Answers a survey lists at each stop; none are surveyed at zero.
    pub(crate) surveying: usize,
    pub(crate) shown: Vec<String>,
    pub(crate) thoughts: Vec<Option<Thought>>,
    pub(crate) refused: Vec<SpeculationError>,
    /// One entry a stop while surveying; only a main action has a survey.
    pub(crate) surveyed: Vec<Option<Survey>>,
}

impl Thinking {
    pub(crate) fn new(viewer: Viewer, hypothesis: Hypothesis, seed: u64) -> Self {
        Self {
            inner: Lookahead::new(viewer, Some(hypothesis.clone()), seed),
            hypothesis,
            surveying: 0,
            shown: Vec::new(),
            thoughts: Vec::new(),
            refused: Vec::new(),
            surveyed: Vec::new(),
        }
    }

    /// The survey draws from a stream of its own, named by the stop's position.
    fn survey(&mut self, stop: &Stop<'_>) {
        let seed = u64::try_from(self.shown.len()).unwrap();
        let mut meter = Meter::new(0);
        match stop.speculate(&self.hypothesis, seed, &mut meter) {
            Ok(root) => {
                assert_eq!(meter.copies, 1, "the copy was not counted");
                self.surveyed
                    .push(Some(survey(stop, &root, self.surveying)));
            }
            Err(refusal) => {
                self.surveyed.push(None);
                self.refused.push(refusal);
            }
        }
    }
}

/// Whether `stop` asks its seat for a main action, the only stop a seat can speculate on.
pub(crate) const fn chooses_main_action(stop: &Stop<'_>) -> bool {
    matches!(stop.question(), QuestionShape::ActionWindow(_))
}

impl Strategy for Thinking {
    fn viewer(&self) -> Viewer {
        self.inner.viewer()
    }

    fn answer(&mut self, stop: &Stop<'_>) -> Result<Command, PolicyFailure> {
        self.shown.push(format!("{stop:?}"));
        let main = chooses_main_action(stop);
        if self.surveying > 0 {
            if main {
                self.survey(stop);
            } else {
                self.surveyed.push(None);
            }
        }
        let command = self.inner.answer(stop);
        self.thoughts.push(self.inner.thought().cloned());
        match self.inner.refused() {
            // Every other stop is part-way through a procedure.
            Some(SpeculationError::Unsettled) if !main => {}
            refused => self.refused.extend(refused.cloned()),
        }
        command
    }

    fn submitted(&mut self, command: &Command, result: SubmissionKind) {
        self.inner.submitted(command, result);
    }
}
