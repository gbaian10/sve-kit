//! Strategies consulted in a seat's place, on the published synthetic match.

#![expect(
    clippy::unwrap_used,
    reason = "A malformed synthetic fixture invalidates these tests."
)]

extern crate alloc;

#[path = "support/fixture.rs"]
mod fixture;
#[path = "support/play_copy.rs"]
mod play_copy;
#[path = "support/table.rs"]
mod table;

use alloc::collections::BTreeSet;
use play_copy::PlayCopy;
use serde_json::{Value, json};
use sve_battle_contract::question::{ChoiceValue, QuestionShape};
use sve_battle_contract::{
    Answer, BattleInput, Command, HostMessage, QuestionId, ReceiptResult, RequestId, Seat,
};
use sve_battle_host::load::PreparedBattle;
use sve_battle_host::wire::viewer_of;
use sve_battle_host::{Consulted, Delivery, LocalSession};
use sve_engine::game::player::{OpeningAnswer, SubmissionKind, Viewer};
use sve_engine::policy::{
    BasicPolicy, Choice, PolicyFailure, RandomPolicy, Roster, Stop, Strategy,
};
use table::{Passive, Watched, absorb, asked, open, play, prepared, published, receipt, setup};

/// A seat's strategy as the fixture names it: a roster kind, the seat's own strategy seed, and
/// for a kind that supposes, the setup's decks as its hypothesis.
fn named(
    prepared: &PreparedBattle,
    setup: &Value,
    seat: Seat,
    strategy: &Value,
) -> Box<dyn Strategy> {
    let kind = Roster::named(strategy["strategy"].as_str().unwrap()).unwrap();
    let seed = strategy
        .get("seed")
        .map_or(0, |seed| seed.as_u64().unwrap());
    let assumed = kind
        .supposes()
        .then(|| prepared.assume(&setup["decks"].to_string()).unwrap());
    kind.seat(viewer_of(seat), assumed, seed)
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
        let setup = &recorded["setup"];
        let mut first = named(&prepared, setup, Seat::P1, &recorded["seats"][0]);
        let mut second = named(&prepared, setup, Seat::P2, &recorded["seats"][1]);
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
    let (random, basic, lookahead) = (
        json!({"strategy":"random","seed":7_u8}),
        json!({"strategy":"basic"}),
        json!({"strategy":"lookahead","seed":3_u8}),
    );
    assert_eq!(
        seated,
        [
            json!([random, basic]),
            json!([basic, random]),
            json!([lookahead, basic])
        ]
    );
}

/// The one-step match of `fixtures/strategy-matches.json` is not the basic policy's: at some
/// question both seats were asked, the one-step seat gave another command. A Worker that plays
/// the recorded match therefore consulted the one-step strategy.
#[test]
fn the_recorded_one_step_seat_answers_otherwise_than_the_basic_policy() {
    let matches: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/strategy-matches.json")).unwrap();
    let recorded = matches
        .iter()
        .find(|recorded| recorded["seats"][0]["strategy"] == "lookahead")
        .unwrap();
    let prepared = PreparedBattle::new(&published().0.to_string(), &published().1).unwrap();
    let mut session = prepared.open(&recorded["setup"].to_string()).unwrap();
    let mut first = BasicPolicy::new(Viewer::P1);
    let mut second = BasicPolicy::new(Viewer::P2);
    let (basic, _winner) = play(&mut session, &mut [&mut first, &mut second]);
    let stated = recorded["steps"].as_array().unwrap();
    let differs = stated.iter().zip(&basic).position(|(one_step, plain)| {
        assert_eq!(
            one_step["question"], plain["question"],
            "the matches parted before"
        );
        one_step["sent"] != plain["sent"]
    });
    let at = differs.unwrap();
    assert_eq!(stated[at]["seat"], "p1");
    assert_eq!(stated[at]["use"], "main_action");
}

/// Each offered copy has a distinct command even when the receipts and winner are the same.
#[test]
fn another_copy_of_the_same_card_differs_at_its_step_by_the_command_alone() {
    let matches: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/strategy-matches.json")).unwrap();
    let recorded = &matches[0];
    let held = recorded["setup"]["decks"][1]["main"].as_array().unwrap();
    assert!(held.iter().all(|card| *card == held[0]), "{held:?}");
    let (document, programs) = published();
    let prepared = PreparedBattle::new(&document.to_string(), &programs).unwrap();
    let stated = recorded["steps"].as_array().unwrap();
    let mut intents = BTreeSet::new();

    for copy in 1..4 {
        let mut session = prepared.open(&recorded["setup"].to_string()).unwrap();
        let mut first = named(
            &prepared,
            &recorded["setup"],
            Seat::P1,
            &recorded["seats"][0],
        );
        let mut second = PlayCopy::new(Viewer::P2, copy);
        let (steps, winner) = play(&mut session, &mut [first.as_mut(), &mut second]);
        let question = json!(second.play_question.unwrap());
        let at = stated
            .iter()
            .position(|step| step["question"] == question)
            .unwrap();
        assert_eq!(
            steps.iter().zip(stated).position(|(now, then)| now != then),
            Some(at)
        );
        assert_eq!(steps[at]["result"], "applied");
        for step in [&steps[at], &stated[at]] {
            intents.insert(
                step["sent"]["answer"]["intent"]
                    .as_str()
                    .unwrap()
                    .to_owned(),
            );
        }
        let mut restated = steps[at].clone();
        restated["sent"] = stated[at]["sent"].clone();
        assert_eq!(restated, stated[at]);
        assert_eq!(winner, recorded["winner"]);
    }
    assert_eq!(intents.len(), 4);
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

#[test]
fn the_turn_planner_plays_the_same_match_when_only_hidden_cards_change() {
    let assets = prepared();
    let play_against = |hidden, strategy: &Value| {
        let decks_with = |card| {
            let mut match_setup = setup(["test-t-anchor", card], "planner-privacy", ["player"; 2]);
            // The passive seat must end before its hand limit makes a card public.
            match_setup["decks"][1]["main"] = json!(vec![card; 7]);
            match_setup
        };
        let actual = decks_with(hidden);
        let supposed = decks_with("test-t-anchor");
        let mut session = assets.open(&actual.to_string()).unwrap();
        let mut active = named(&assets, &supposed, Seat::P1, strategy);
        play(&mut session, &mut [active.as_mut(), &mut Passive])
    };
    let planner = json!({"strategy":"fable-v2.1@456","seed":11_u8});
    let (steps, winner) = play_against("test-t-anchor", &planner);
    assert_eq!(winner, json!(Seat::P1));
    assert!(steps.iter().all(|step| step["result"] == "applied"));
    let (other_steps, other_winner) = play_against("test-t-unused", &planner);
    assert!(steps == other_steps, "the planner's match diverged");
    assert_eq!(winner, other_winner);

    let (basic, _) = play_against("test-t-anchor", &json!({"strategy":"basic"}));
    let (planned, baseline) = steps.iter().zip(&basic).find(|(a, b)| a != b).unwrap();
    assert_eq!(planned["seat"], "p1");
    assert_eq!(planned["use"], "main_action");
    assert_eq!(planned["question"], baseline["question"]);
    assert_ne!(planned["sent"], baseline["sent"]);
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
                let mut latest = [None, None];
                absorb(&session.start(), &mut latest);
                let mut strategy = RandomPolicy::new(seed, viewer_of(seat));
                let turn = session
                    .consult(seat, RequestId::new("first".into()), &mut strategy)
                    .unwrap();
                absorb(&turn.deliveries, &mut latest);
                latest
                    .iter()
                    .flatten()
                    .find_map(|update| update.observation().unwrap().turn.first_player)
                    .unwrap()
            })
            .collect::<Vec<_>>()
    };
    let first = choices(Seat::P1);
    assert!(first.contains(&Seat::P1) && first.contains(&Seat::P2));
    assert_eq!(first, choices(Seat::P1));
    assert_ne!(first, choices(Seat::P2));
}

/// Consult the recorded match's strategies with these seat controls, finding a strategy
/// seat's question from the session and a player seat's from its updates. Returns every
/// consult (seat, question id, command, receipt) and the messages `watched` was sent.
fn consult_all(recorded: &Value, control: [&str; 2], watched: Seat) -> (Vec<Value>, Vec<String>) {
    let prepared = PreparedBattle::new(&published().0.to_string(), &published().1).unwrap();
    let field = |pointer: &str| recorded.pointer(pointer).unwrap();
    let mut setup = field("/setup").clone();
    *setup.pointer_mut("/control").unwrap() = json!(control);
    let mut session = prepared.open(&setup.to_string()).unwrap();
    let mut first = named(&prepared, field("/setup"), Seat::P1, field("/seats/0"));
    let mut second = named(&prepared, field("/setup"), Seat::P2, field("/seats/1"));
    let [p1, p2] = control;
    let strategic = |seat: Seat| match seat {
        Seat::P1 => p1 == "strategy",
        Seat::P2 => p2 == "strategy",
    };
    let mut seen = Vec::new();
    let mut keep = |deliveries: &[Delivery]| {
        for delivery in deliveries {
            if strategic(delivery.seat) {
                // A strategy seat is told receipts and a stop, never a board.
                assert!(
                    matches!(
                        delivery.message,
                        HostMessage::Receipt(_) | HostMessage::HostError(_)
                    ),
                    "a strategy seat was sent {:?}",
                    delivery.message
                );
            }
            if delivery.seat == watched {
                seen.push(serde_json::to_string(&delivery.message).unwrap());
            }
        }
    };
    let mut latest = [None, None];
    let started = session.start();
    keep(&started);
    absorb(&started, &mut latest);
    let mut steps = Vec::new();
    loop {
        assert!(steps.len() < 1_000, "the synthetic match must end");
        let from_session = [Seat::P1, Seat::P2]
            .into_iter()
            .filter(|seat| strategic(*seat))
            .find_map(|seat| session.question(seat).map(|id| (seat, id.clone())));
        let from_updates = asked(&latest)
            .filter(|(seat, _)| !strategic(*seat))
            .map(|(seat, question)| (seat, question.id.clone()));
        let Some((seat, id)) = from_session.or(from_updates) else {
            break;
        };
        let chosen: &mut dyn Strategy = if seat == Seat::P1 {
            first.as_mut()
        } else {
            second.as_mut()
        };
        let request = RequestId::new(format!("r{}", steps.len()));
        let consulted = session.consult(seat, request, chosen).unwrap();
        steps.push(json!({"seat": seat, "question": id, "sent": consulted.sent,
            "result": receipt(&consulted.deliveries)}));
        keep(&consulted.deliveries);
        absorb(&consulted.deliveries, &mut latest);
    }
    assert_eq!(session.stopped(), None, "the host stopped");
    (steps, seen)
}

/// A strategy seat changes only what the host sends that seat: the same strategies give the
/// same commands to the same question ids, and the other seat receives the same bytes.
#[test]
fn a_strategy_seat_plays_the_same_match_without_boards() {
    let matches: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/strategy-matches.json")).unwrap();
    for recorded in &matches {
        for (control, watched) in [
            (["strategy", "player"], Seat::P2),
            (["player", "strategy"], Seat::P1),
        ] {
            let (players, reference) = consult_all(recorded, ["player", "player"], watched);
            let (strategic, seen) = consult_all(recorded, control, watched);
            assert_eq!(strategic, players, "{control:?} answered otherwise");
            assert_eq!(seen, reference, "{watched:?} was sent other messages");
            assert!(strategic.iter().all(|step| step["result"] == "applied"));
        }
    }
}

/// Answers given before the start can ask a strategy seat; it still may not concede.
#[test]
fn a_strategy_seat_cannot_concede_before_the_start() {
    let matches: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/strategy-matches.json")).unwrap();
    let recorded = &matches[0];
    let prepared = PreparedBattle::new(&published().0.to_string(), &published().1).unwrap();
    let mut setup = recorded["setup"].clone();
    setup["control"] = json!(["player", "strategy"]);
    let mut session = prepared.open(&setup.to_string()).unwrap();
    drop(session.baseline(Seat::P1));
    for (index, step) in recorded["steps"].as_array().unwrap().iter().enumerate() {
        if session.question(Seat::P2).is_some() {
            break;
        }
        assert_eq!(
            step["seat"], "p1",
            "the player seat answers until the strategy seat is asked"
        );
        let answer = sve_battle_contract::Submit {
            request_id: RequestId::new(format!("r{index}")),
            command: serde_json::from_value(step["sent"].clone()).unwrap(),
        };
        assert_eq!(
            receipt(&session.submit(Seat::P1, &answer)),
            Some(ReceiptResult::Applied)
        );
    }
    let asked = session.question(Seat::P2).cloned();
    assert!(
        asked.is_some(),
        "the strategy seat is asked before the start"
    );
    let concede = sve_battle_contract::Submit {
        request_id: RequestId::new("early".into()),
        command: Command::Concede,
    };
    let refused = session.submit(Seat::P2, &concede);
    assert_eq!(receipt(&refused), Some(ReceiptResult::Rejected));
    assert_eq!(refused.len(), 1);
    assert_eq!(session.question(Seat::P2).cloned(), asked);
}

/// A strategy seat has no channel to rebuild, is not consulted while it waits, and refuses a
/// stale answer before any native call.
#[test]
fn a_strategy_seat_refuses_what_it_was_not_asked() {
    let matches: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/strategy-matches.json")).unwrap();
    let recorded = &matches[0];
    let prepared = PreparedBattle::new(&published().0.to_string(), &published().1).unwrap();
    let mut setup = recorded["setup"].clone();
    setup["control"] = json!(["strategy", "player"]);
    let mut session = prepared.open(&setup.to_string()).unwrap();
    let started = session.start();
    assert!(started.iter().all(|delivery| delivery.seat == Seat::P2));
    assert_eq!(session.baseline(Seat::P1), Vec::<Delivery>::new());
    let first_question = session.question(Seat::P1).cloned().unwrap();
    let mut first = named(
        &prepared,
        &recorded["setup"],
        Seat::P1,
        &recorded["seats"][0],
    );
    let mut latest = [None, None];
    absorb(&started, &mut latest);
    // Let the strategy seat answer until it waits while the player seat is asked.
    let mut answered = None;
    for step in 0_u16.. {
        assert!(step < 1_000, "the player seat is never asked");
        if session.question(Seat::P1).is_none() {
            assert!(asked(&latest).is_some_and(|(seat, _)| seat == Seat::P2));
            break;
        }
        let consulted = session
            .consult(Seat::P1, RequestId::new(format!("r{step}")), first.as_mut())
            .unwrap();
        answered = answered.or(consulted.sent);
        absorb(&consulted.deliveries, &mut latest);
    }
    assert_eq!(session.question(Seat::P1), None);
    let mut watched = Watched::new(BasicPolicy::new(Viewer::P1));
    let waiting = session
        .consult(Seat::P1, RequestId::new("waiting".into()), &mut watched)
        .unwrap();
    assert_eq!(waiting.sent, None);
    assert_eq!(receipt(&waiting.deliveries), Some(ReceiptResult::Rejected));
    assert_eq!(watched.shown, Vec::<String>::new());
    // The first answer the strategy sent, sent again after it was accepted.
    let command = answered.unwrap();
    assert!(
        matches!(&command, Command::Answer { question_id, .. } if *question_id == first_question)
    );
    let stale = sve_battle_contract::Submit {
        request_id: RequestId::new("stale".into()),
        command,
    };
    let refused = session.submit(Seat::P1, &stale);
    assert_eq!(receipt(&refused), Some(ReceiptResult::Rejected));
    assert_eq!(refused.len(), 1);
    assert_eq!(session.question(Seat::P1), None);
    assert!(asked(&latest).is_some_and(|(seat, _)| seat == Seat::P2));
    // A waiting strategy seat may still concede, as a waiting player seat may.
    let conceded = session.submit(
        Seat::P1,
        &sve_battle_contract::Submit {
            request_id: RequestId::new("concede".into()),
            command: Command::Concede,
        },
    );
    assert_eq!(receipt(&conceded), Some(ReceiptResult::Applied));
    absorb(&conceded, &mut latest);
    assert!(latest.iter().flatten().all(|update| matches!(
        update.input,
        BattleInput::Finished {
            winner: Some(Seat::P2),
            ..
        }
    )));
}
