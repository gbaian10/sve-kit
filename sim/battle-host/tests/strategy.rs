//! Strategies consulted in a seat's place, on the published synthetic match.

#![expect(
    clippy::unwrap_used,
    reason = "A malformed synthetic fixture invalidates these tests."
)]

#[path = "support/fixture.rs"]
mod fixture;

use serde::Deserialize;
use serde_json::{Value, json};
use sve_battle_contract::question::{ChoiceValue, MainIntent, Question, QuestionShape};
use sve_battle_contract::{
    Answer, BattleInput, BattleUpdate, Command, HostMessage, QuestionId, ReceiptResult, RequestId,
    Seat,
};
use sve_battle_host::load::PreparedBattle;
use sve_battle_host::wire::viewer_of;
use sve_battle_host::{Consulted, Delivery, LocalSession};
use sve_engine::game::player::{OpeningAnswer, SubmissionKind, Viewer};
use sve_engine::policy::{BasicPolicy, Choice, PolicyFailure, RandomPolicy, Stop, Strategy};

fn published() -> (Value, String) {
    serde_json::from_str(include_str!("fixtures/published-battle.json")).unwrap()
}

/// The synthetic export with its second card given an empty program, so a deck can hold a
/// printing the other deck does not.
fn prepared() -> PreparedBattle {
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

fn setup(decks: [&str; 2], seed: &str, control: [&str; 2]) -> Value {
    let deck = |card: &str| {
        json!({"construction":{"kind":"class","value":"ニュートラル"},
            "main":vec![card; 8],"evolve":[]})
    };
    json!({"decks":decks.map(deck),"first_chooser":"p1","seed":seed,"control":control,
        "max_submissions":10_u8})
}

fn open(decks: [&str; 2], seed: &str) -> LocalSession {
    let setup = setup(decks, seed, ["player", "player"]);
    prepared().open(&setup.to_string()).unwrap()
}

type Latest = [Option<BattleUpdate>; 2];

fn absorb(deliveries: &[Delivery], latest: &mut Latest) {
    for delivery in deliveries {
        if let HostMessage::Update(update) = &delivery.message {
            let [first, second] = latest;
            let slot = if delivery.seat == Seat::P1 {
                first
            } else {
                second
            };
            *slot = Some((**update).clone());
        }
    }
}

fn asked(latest: &Latest) -> Option<(Seat, &Question)> {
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

fn receipt(deliveries: &[Delivery]) -> Option<ReceiptResult> {
    deliveries
        .iter()
        .find_map(|delivery| match &delivery.message {
            HostMessage::Receipt(receipt) => Some(receipt.result()),
            HostMessage::Ready(_) | HostMessage::Update(_) | HostMessage::HostError(_) => None,
        })
}

/// Kinds of the events the answering seat was told, in order: what its answer did.
fn caused(seat: Seat, deliveries: &[Delivery]) -> String {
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
fn play(session: &mut LocalSession, seats: &mut [&mut dyn Strategy; 2]) -> (Vec<Value>, Value) {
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

/// A seat's strategy as the fixture names it.
#[derive(Deserialize)]
#[serde(tag = "strategy", rename_all = "snake_case", deny_unknown_fields)]
enum Named {
    Random { seed: u64 },
    Basic,
}

fn named(seat: Seat, strategy: &Value) -> Box<dyn Strategy> {
    let viewer = viewer_of(seat);
    match Named::deserialize(strategy).unwrap() {
        Named::Random { seed } => Box::new(RandomPolicy::new(seed, viewer)),
        Named::Basic => Box::new(BasicPolicy::new(viewer)),
    }
}

/// The WebAssembly test plays `fixtures/strategy-matches.json` too: a strategy gives the same
/// answer to the same question on both targets.
#[test]
fn both_baselines_finish_matches_with_the_recorded_answers() {
    let matches: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/strategy-matches.json")).unwrap();
    let (document, programs) = published();
    let prepared = PreparedBattle::new(&document.to_string(), &programs).unwrap();
    let mut seated = Vec::new();
    for recorded in &matches {
        let mut session = prepared.open(&recorded["setup"].to_string()).unwrap();
        let mut first = named(Seat::P1, &recorded["seats"][0]);
        let mut second = named(Seat::P2, &recorded["seats"][1]);
        let (steps, winner) = play(&mut session, &mut [first.as_mut(), second.as_mut()]);
        let played = json!({"setup": recorded["setup"], "seats": recorded["seats"],
            "steps": steps, "winner": winner});
        assert_eq!(&played, recorded, "the match as played now:\n{played:#}");
        assert!(
            steps.iter().all(|step| step["result"] == "applied"),
            "a baseline's answer was refused"
        );
        seated.push(recorded["seats"].clone());
    }
    let (random, basic) = (
        json!({"strategy":"random","seed":7_u8}),
        json!({"strategy":"basic"}),
    );
    assert_eq!(seated, [json!([random, basic]), json!([basic, random])]);
}

/// The basic policy, except that the first card it plays is the last copy it is offered.
struct OtherCopy {
    inner: BasicPolicy,
    swapped: Option<QuestionId>,
}

impl Strategy for OtherCopy {
    fn viewer(&self) -> Viewer {
        self.inner.viewer()
    }

    fn answer(&mut self, stop: &Stop<'_>) -> Result<Command, PolicyFailure> {
        let command = self.inner.answer(stop)?;
        let (
            None,
            QuestionShape::ActionWindow { intents },
            Command::Answer {
                answer:
                    Answer::ActionWindow {
                        intent,
                        target: None,
                    },
                ..
            },
        ) = (&self.swapped, &stop.wire().shape, &command)
        else {
            return Ok(command);
        };
        let play = |option: &MainIntent| match option {
            MainIntent::Play { id, .. } => Some(id.clone()),
            MainIntent::Activate { .. }
            | MainIntent::Evolve { .. }
            | MainIntent::Attack { .. }
            | MainIntent::EndPhase { .. } => None,
        };
        let plays: Vec<_> = intents.iter().filter_map(play).collect();
        let Some(other) = plays
            .last()
            .filter(|other| plays.contains(intent) && *other != intent)
        else {
            return Ok(command);
        };
        self.swapped = Some(stop.wire().id.clone());
        Ok(Command::Answer {
            question_id: stop.wire().id.clone(),
            answer: Answer::ActionWindow {
                intent: other.clone(),
                target: None,
            },
        })
    }

    fn submitted(&mut self, command: &Command, result: SubmissionKind) {
        self.inner.submitted(command, result);
    }
}

/// Neither the receipt, the events nor the result tell two copies of one card apart: the
/// command sent is what names the answer, here and on the WebAssembly target.
#[test]
fn another_copy_of_the_same_card_differs_at_its_step_by_the_command_alone() {
    let matches: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/strategy-matches.json")).unwrap();
    let recorded = &matches[0];
    let held = recorded["setup"]["decks"][1]["main"].as_array().unwrap();
    assert!(held.iter().all(|card| *card == held[0]), "{held:?}");
    let (document, programs) = published();
    let prepared = PreparedBattle::new(&document.to_string(), &programs).unwrap();
    let mut session = prepared.open(&recorded["setup"].to_string()).unwrap();
    let mut first = named(Seat::P1, &recorded["seats"][0]);
    let mut second = OtherCopy {
        inner: BasicPolicy::new(Viewer::P2),
        swapped: None,
    };
    let (steps, winner) = play(&mut session, &mut [first.as_mut(), &mut second]);

    let question = json!(second.swapped.unwrap());
    let stated = recorded["steps"].as_array().unwrap();
    let at = stated.iter().position(|step| step["question"] == question);
    let differs = steps.iter().zip(stated).position(|(now, then)| now != then);
    assert_eq!(differs, at);
    let mut restated = steps[at.unwrap()].clone();
    assert_ne!(restated["sent"], stated[at.unwrap()]["sent"]);
    restated["sent"] = stated[at.unwrap()]["sent"].clone();
    assert_eq!(restated, stated[at.unwrap()]);
    assert_eq!(winner, recorded["winner"]);
}

/// Answers through `inner` and keeps everything it was shown and told.
struct Watched<S> {
    inner: S,
    shown: Vec<String>,
    told: Vec<SubmissionKind>,
}

impl<S> Watched<S> {
    const fn new(inner: S) -> Self {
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
struct Passive;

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

#[test]
fn a_strategy_is_shown_nothing_the_other_seat_holds_privately() {
    const SEED: &str = "kept-by-the-authority";
    let watch = |hidden: &str| {
        let mut session = open(["test-t-anchor", hidden], SEED);
        let mut active = Watched::new(BasicPolicy::new(Viewer::P1));
        let mut passive = Watched::new(Passive);
        let (steps, _) = play(&mut session, &mut [&mut active, &mut passive]);
        assert_eq!(steps.len(), active.told.len() + passive.told.len());
        (active.shown, passive.shown)
    };
    let (active, same_cards) = watch("test-t-anchor");
    let (against_other_cards, other_cards) = watch("test-t-unused");

    // The passive seat's cards stay in its deck and hand to the end: whichever they are, the
    // other seat's strategy is shown the same match.
    assert!(active.len() > 4, "{}", active.len());
    assert_eq!(active, against_other_cards);
    // The seat that holds them is shown them.
    assert_ne!(same_cards, other_cards);
    let names = |shown: &[String], printing: &str| shown.iter().any(|stop| stop.contains(printing));
    assert!(names(&other_cards, "test-t-unused"));
    assert!(names(&against_other_cards, "test-t-anchor"));
    assert!(!names(&against_other_cards, "t-unused"));
    for shown in [&active, &against_other_cards, &same_cards, &other_cards] {
        assert!(!names(shown, SEED), "a strategy was shown the engine seed");
    }
}

/// Sends the same thing at every stop.
struct Fixed(Result<Command, PolicyFailure>);

impl Strategy for Fixed {
    fn viewer(&self) -> Viewer {
        Viewer::P1
    }

    fn answer(&mut self, _stop: &Stop<'_>) -> Result<Command, PolicyFailure> {
        self.0.clone()
    }

    fn submitted(&mut self, _command: &Command, _result: SubmissionKind) {}
}

/// Makes the same choice from the typed domain at every stop.
struct Typed(Choice);

impl Strategy for Typed {
    fn viewer(&self) -> Viewer {
        Viewer::P1
    }

    fn answer(&mut self, stop: &Stop<'_>) -> Result<Command, PolicyFailure> {
        stop.command(&self.0)
            .map_err(|_unstated| PolicyFailure::InvalidQuestion)
    }

    fn submitted(&mut self, _command: &Command, _result: SubmissionKind) {}
}

fn open_question(session: &mut LocalSession, seat: Seat) -> Option<QuestionId> {
    let mut latest = [None, None];
    absorb(&session.baseline(seat), &mut latest);
    asked(&latest).map(|(_, question)| question.id.clone())
}

#[test]
fn a_command_answers_only_the_question_its_strategy_was_shown() {
    let mut session = open(["test-t-anchor", "test-t-anchor"], "bound");
    let mut latest = [None, None];
    absorb(&session.start(), &mut latest);
    let (seat, question) = asked(&latest).unwrap();
    assert_eq!(seat, Seat::P1);
    let opening = question.id.clone();
    let QuestionShape::Choose { options, .. } = &question.shape else {
        panic!("the match opens by choosing who plays first");
    };
    let second = ChoiceValue::Seat { player: Seat::P2 };
    let second = options.iter().find(|option| option.value == second);
    let second = second.unwrap().id.clone();
    let mut request = 0_u8;
    let mut consult = |host: &mut LocalSession, strategy: &mut dyn Strategy| {
        request += 1;
        host.consult(Seat::P1, RequestId::new(format!("r{request}")), strategy)
    };
    let refused = |consulted: &Consulted| {
        assert_eq!(
            receipt(&consulted.deliveries),
            Some(ReceiptResult::Rejected)
        );
        assert_eq!(consulted.deliveries.len(), 1, "a refusal changes nothing");
    };

    // A command names its question: another one's is not this one's.
    let elsewhere = Command::Answer {
        question_id: QuestionId::new("p1-q9".into()),
        answer: fixture::passive(question),
    };
    let mut misdirected = Watched::new(Fixed(Ok(elsewhere)));
    refused(&consult(&mut session, &mut misdirected).unwrap());
    assert_eq!(misdirected.told, [SubmissionKind::Rejected]);
    let mut concession = Watched::new(Fixed(Ok(Command::Concede)));
    refused(&consult(&mut session, &mut concession).unwrap());
    assert_eq!(concession.told, [SubmissionKind::Rejected]);
    // The stop states only choices from its own question: one for another stage has no command.
    let mut keep = Watched::new(Typed(Choice::Opening(OpeningAnswer::Keep)));
    assert_eq!(
        consult(&mut session, &mut keep),
        Err(PolicyFailure::InvalidQuestion)
    );
    assert_eq!(keep.told, []);
    assert_eq!(open_question(&mut session, Seat::P1), Some(opening.clone()));

    // A strategy without an answer submits nothing.
    let mut stuck = Watched::new(Fixed(Err(PolicyFailure::NoSolution)));
    assert_eq!(
        consult(&mut session, &mut stuck),
        Err(PolicyFailure::NoSolution)
    );
    assert_eq!(stuck.told, []);
    assert_eq!(open_question(&mut session, Seat::P1), Some(opening.clone()));

    // A choice from the typed domain is sent as the option the contract lists for it.
    let first = Choice::Opening(OpeningAnswer::FirstPlayer(Viewer::P2));
    let mut chooser = Watched::new(Typed(first));
    let chosen = consult(&mut session, &mut chooser).unwrap();
    let stated = Command::Answer {
        question_id: opening,
        answer: Answer::Choose {
            chosen: vec![second],
        },
    };
    assert_eq!(chosen.sent, Some(stated));
    assert_eq!(receipt(&chosen.deliveries), Some(ReceiptResult::Applied));
    assert_eq!(chooser.told, [SubmissionKind::Applied]);
    assert_eq!(chooser.shown.len(), 1);
}

#[test]
fn a_seat_that_is_not_asked_gets_a_refusal_and_its_strategy_no_stop() {
    let unasked = |host: &mut LocalSession, seat: &str| {
        let mut strategy = Watched::new(Passive);
        let request = RequestId::new("r1".into());
        let consulted = host.consult_named(seat, request, &mut strategy).unwrap();
        assert_eq!(strategy.shown, Vec::<String>::new());
        assert_eq!(consulted.sent, None);
        consulted.deliveries
    };

    // The first chooser is asked first; the other seat waits.
    let mut session = open(["test-t-anchor", "test-t-anchor"], "unasked");
    let _opening = session.start();
    assert_eq!(
        receipt(&unasked(&mut session, "p2")),
        Some(ReceiptResult::Rejected)
    );
    assert_eq!(
        open_question(&mut session, Seat::P1),
        Some(QuestionId::new("p1-q1".into()))
    );

    // A seat the host's own policy answers has no channel to be consulted on.
    let policy_seat = setup(
        ["test-t-anchor", "test-t-anchor"],
        "unasked",
        ["player", "policy"],
    );
    let mut hosted = prepared().open(&policy_seat.to_string()).unwrap();
    let _baseline = hosted.start();
    assert_eq!(
        receipt(&unasked(&mut hosted, "p2")),
        Some(ReceiptResult::Rejected)
    );

    // An unknown seat name stops interaction, and a stopped host asks nobody.
    let stopped = |deliveries: &[Delivery]| {
        deliveries
            .iter()
            .any(|delivery| matches!(delivery.message, HostMessage::HostError(_)))
    };
    assert!(stopped(&unasked(&mut hosted, "p3")));
    assert!(stopped(&unasked(&mut hosted, "p1")));
}

#[test]
fn a_strategy_for_the_other_seat_never_receives_the_open_question() {
    let mut session = open(["test-t-anchor", "test-t-unused"], "seats");
    let _opening = session.start();
    let question = open_question(&mut session, Seat::P1).unwrap();
    let mut other = Watched::new(RandomPolicy::new(7, Viewer::P2));
    let consulted = session
        .consult(Seat::P1, RequestId::new("wrong-seat".into()), &mut other)
        .unwrap();
    assert_eq!(other.shown, Vec::<String>::new());
    assert_eq!(other.told, []);
    assert_eq!(consulted.sent, None);
    assert_eq!(
        receipt(&consulted.deliveries),
        Some(ReceiptResult::Rejected)
    );
    assert_eq!(open_question(&mut session, Seat::P1), Some(question));
}

#[test]
fn random_seats_draw_reproducibly_from_separate_streams() {
    let prepared = prepared();
    let choices = |seat| {
        let mut options = setup(["test-t-anchor"; 2], "fixed", ["player"; 2]);
        options["first_chooser"] = json!(seat);
        let setup = options.to_string();
        (0..12)
            .map(|seed| {
                let mut session = prepared.open(&setup).unwrap();
                let _opening = session.start();
                let mut strategy = RandomPolicy::new(seed, viewer_of(seat));
                let turn = session
                    .consult(seat, RequestId::new("first".into()), &mut strategy)
                    .unwrap();
                turn.deliveries
                    .iter()
                    .find_map(|delivery| match &delivery.message {
                        HostMessage::Update(update) => update.observation.turn.first_player,
                        HostMessage::Ready(_)
                        | HostMessage::Receipt(_)
                        | HostMessage::HostError(_) => None,
                    })
                    .unwrap()
            })
            .collect::<Vec<_>>()
    };
    let first = choices(Seat::P1);
    assert!(first.contains(&Seat::P1) && first.contains(&Seat::P2));
    assert_eq!(first, choices(Seat::P1));
    assert_ne!(first, choices(Seat::P2));
}
