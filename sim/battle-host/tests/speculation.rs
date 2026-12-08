//! Strategies that suppose the cards their seat cannot see, on the published synthetic match.

#![expect(
    clippy::unwrap_used,
    reason = "A malformed synthetic fixture invalidates these tests."
)]

#[path = "support/fixture.rs"]
mod fixture;
#[path = "support/table.rs"]
mod table;

use serde_json::{Value, json};
use sve_battle_contract::{Command, RequestId, Seat};
use sve_battle_host::LocalSession;
use sve_battle_host::load::{LoadError, PreparedBattle};
use sve_engine::game::player::{Hypothesis, SpeculationError, SubmissionKind, Viewer};
use sve_engine::policy::{
    BasicPolicy, Lookahead, Meter, OwnedStop, PolicyFailure, Stop, Strategy, Thought,
};
use table::{
    Passive, Survey, Thinking, chooses_main_action, everything_shown, open, play, prepared,
    published, survey,
};

/// Two assumed lists in seat order, as the host is given them.
fn lists(mains: [&[&str]; 2]) -> String {
    let deck = |main: &[&str]| json!({"construction":{"kind":"class","value":"ニュートラル"},"main":main,"evolve":[]});
    json!(mains.map(deck)).to_string()
}

/// Eight copies of one card for each seat, as the table's own setups hold.
fn assumed(decks: [&str; 2]) -> Hypothesis {
    let [first, second] = decks.map(|card| [card; 8]);
    prepared().assume(&lists([&first, &second])).unwrap()
}

fn applied(steps: &[Value]) -> bool {
    steps.iter().all(|step| step["result"] == "applied")
}

/// The other seat never shows a card, so two matches that differ only in what it holds are the
/// same match to this seat: its strategy must find the same answers at the same price.
#[test]
fn a_seat_supposes_the_same_games_whatever_the_other_seat_holds() {
    let watch = |hidden: &str| {
        let mut session = open(["test-t-anchor", hidden], "kept-by-the-authority");
        let supposed = assumed(["test-t-anchor", "test-t-anchor"]);
        let mut active = Thinking::new(Viewer::P1, supposed, 11);
        // A step's value is everything the seat would be shown after it.
        active.inner = active.inner.valuing(everything_shown);
        active.surveying = 64;
        let (steps, winner) = play(&mut session, &mut [&mut active, &mut Passive]);
        assert_eq!(active.refused, []);
        (active.thoughts, active.surveyed, steps, winner)
    };
    let (thoughts, surveyed, steps, winner) = watch("test-t-anchor");
    let (against_other_cards, other_surveyed, other_steps, other_winner) = watch("test-t-unused");

    // Candidates, their values, the choice and the count of what the think spent.
    assert_eq!(thoughts, against_other_cards);
    // And all a supposed game can tell its seat, the other seat's supposed question included.
    assert_eq!(surveyed, other_surveyed);
    assert_eq!(surveyed.len(), thoughts.len());
    assert_eq!((&steps, &winner), (&other_steps, &other_winner));
    assert!(applied(&steps), "{steps:#?}");
    let thoughts: Vec<&Thought> = thoughts.iter().flatten().collect();
    assert!(thoughts.len() > 4, "{}", thoughts.len());
    // The seat did see alternatives: some stop had several answers that led to different boards.
    assert!(thoughts.iter().any(|thought| {
        let valued: Vec<i64> = thought.scores.iter().flatten().copied().collect();
        valued.len() > 1 && valued.iter().any(|score| *score != valued[0])
    }));
    for thought in thoughts {
        assert_eq!(thought.candidates.len(), thought.scores.len());
        assert_eq!(
            thought.meter.copies,
            u64::try_from(thought.candidates.len()).unwrap() + 1
        );
        assert!(thought.meter.edges >= thought.meter.copies - 1);
        assert_eq!(thought.meter.rejected, 0);
        let best = thought.scores.iter().flatten().max();
        let chosen = thought.chosen.map(|index| thought.scores[index]);
        assert_eq!(chosen.flatten().as_ref(), best);
    }
}

/// Surveys every stop twice from equal inputs, then answers as the basic policy does without
/// regard to what it found.
struct Idle {
    basic: BasicPolicy,
    hypothesis: Hypothesis,
    surveyed: Vec<[Survey; 2]>,
    /// Stops part-way through a procedure, which no seat speculates on.
    unsettled: usize,
}

fn assert_unsettled(stop: &Stop<'_>, hypothesis: &Hypothesis, seed: u64) {
    let mut meter = Meter::new(0);
    let refused = stop.speculate(hypothesis, seed, &mut meter).err();
    assert_eq!(
        refused,
        Some(SpeculationError::Unsettled),
        "only a main action can consult the hypothesis"
    );
    assert_eq!(meter, Meter::new(0), "a refusal made a copy");
}

impl Idle {
    fn survey(&mut self, stop: &Stop<'_>) {
        let seed = u64::try_from(self.surveyed.len()).unwrap();
        if !chooses_main_action(stop) {
            assert_unsettled(stop, &self.hypothesis, seed);
            self.unsettled = self.unsettled.saturating_add(1);
            return;
        }
        let twice = [(); 2].map(|()| {
            let mut meter = Meter::new(0);
            let root = stop.speculate(&self.hypothesis, seed, &mut meter).unwrap();
            survey(stop, &root, 64)
        });
        self.surveyed.push(twice);
    }
}

impl Strategy for Idle {
    fn viewer(&self) -> Viewer {
        self.basic.viewer()
    }

    fn answer(&mut self, stop: &Stop<'_>) -> Result<Command, PolicyFailure> {
        self.survey(stop);
        self.basic.answer(stop)
    }

    fn submitted(&mut self, command: &Command, result: SubmissionKind) {
        self.basic.submitted(command, result);
    }
}

fn basic_match(session: &mut LocalSession, first: &mut dyn Strategy) -> (Vec<Value>, Value) {
    let mut second = BasicPolicy::new(Viewer::P2);
    play(session, &mut [first, &mut second])
}

#[test]
fn speculation_leaves_the_match_as_it_would_have_been_played() {
    let decks = ["test-t-anchor", "test-t-unused"];
    let plain = basic_match(
        &mut open(decks, "unmoved"),
        &mut BasicPolicy::new(Viewer::P1),
    );
    let mut idle = Idle {
        basic: BasicPolicy::new(Viewer::P1),
        hypothesis: assumed(decks),
        surveyed: Vec::new(),
        unsettled: 0,
    };
    let surveyed = basic_match(&mut open(decks, "unmoved"), &mut idle);

    assert_eq!(surveyed, plain);
    assert!(applied(&plain.0));
    assert!(idle.surveyed.len() > 2, "{}", idle.surveyed.len());
    assert!(idle.unsettled > 2, "{}", idle.unsettled);
    let mut stepped = 0;
    for [(outcomes, meter), again] in &idle.surveyed {
        // Equal inputs: the same outcomes for the same count.
        assert_eq!(&(outcomes.clone(), *meter), again);
        // Every listed answer was one the rules took: the one refusal is the survey's own
        // unlisted answer. Each step made one branch.
        assert_eq!(meter.rejected, 1);
        assert_eq!(meter.faults, 0);
        assert_eq!(meter.copies, u64::try_from(outcomes.len()).unwrap() + 1);
        stepped += meter.edges;
    }
    assert!(
        stepped > u64::try_from(idle.surveyed.len()).unwrap(),
        "{stepped}"
    );
}

#[test]
fn one_step_seats_finish_a_match_against_each_other() {
    let decks = ["test-t-anchor", "test-t-unused"];
    let mut session = open(decks, "both-suppose");
    let mut first = Thinking::new(Viewer::P1, assumed(decks), 3);
    let mut second = Thinking::new(Viewer::P2, assumed(decks), 4);
    let (steps, winner) = play(&mut session, &mut [&mut first, &mut second]);

    assert!(applied(&steps), "{steps:#?}");
    assert!(
        winner == json!(Seat::P1) || winner == json!(Seat::P2),
        "{winner}"
    );
    for seat in [&first, &second] {
        assert_eq!(seat.refused, []);
        assert!(seat.thoughts.iter().flatten().count() > 1);
    }
}

/// Without a hypothesis nothing can be supposed, and the seat is the basic policy.
#[test]
fn a_seat_that_assumes_nothing_answers_as_the_basic_policy() {
    let decks = ["test-t-anchor", "test-t-unused"];
    let plain = basic_match(&mut open(decks, "plain"), &mut BasicPolicy::new(Viewer::P1));
    let mut unassuming = Lookahead::new(Viewer::P1, None, 9);
    let played = basic_match(&mut open(decks, "plain"), &mut unassuming);

    assert_eq!(played, plain);
    assert_eq!(unassuming.refused(), Some(&SpeculationError::Unavailable));
    assert_eq!(unassuming.thought(), None);
}

#[test]
fn a_think_keeps_to_its_budget_and_to_the_answers_it_may_list() {
    let decks = ["test-t-anchor", "test-t-unused"];
    let mut frugal = Thinking::new(Viewer::P1, assumed(decks), 3);
    frugal.inner = frugal.inner.limited(2, 64);
    let mut narrow = Thinking::new(Viewer::P2, assumed(decks), 4);
    narrow.inner = narrow.inner.limited(u64::MAX, 1);
    let (steps, _winner) = play(&mut open(decks, "limited"), &mut [&mut frugal, &mut narrow]);

    assert!(applied(&steps), "{steps:#?}");
    let frugal: Vec<&Thought> = frugal.thoughts.iter().flatten().collect();
    assert!(frugal.iter().all(|thought| thought.meter.edges <= 2));
    // An answer the budget did not reach has no value, and none is invented for it.
    assert!(frugal.iter().any(|thought| thought.scores.contains(&None)));
    let narrow: Vec<&Thought> = narrow.thoughts.iter().flatten().collect();
    assert!(
        narrow
            .iter()
            .all(|thought| thought.candidates.len() <= 1 && thought.meter.budget == 5_000)
    );
    assert!(narrow.iter().any(|thought| thought.partial));
}

/// What a fresh one-step seat makes of a stop: its answer, its think and why it could not.
type Answered = (
    Result<Command, PolicyFailure>,
    Option<Thought>,
    Option<SpeculationError>,
);

fn think_once(stop: &Stop<'_>, hypothesis: &Hypothesis, seed: u64) -> Answered {
    let viewer = stop.observation().viewer;
    let mut fresh = Lookahead::new(viewer, Some(hypothesis.clone()), seed);
    let answer = fresh.answer(stop);
    (answer, fresh.thought().cloned(), fresh.refused().cloned())
}

/// A one-step seat that also copies each main-action stop it is shown, with its record and a
/// fresh seat's answer there, before the match moves on.
struct Keeping {
    driver: Lookahead,
    hypothesis: Hypothesis,
    kept: Vec<(OwnedStop, String, Answered)>,
}

impl Strategy for Keeping {
    fn viewer(&self) -> Viewer {
        self.driver.viewer()
    }

    fn answer(&mut self, stop: &Stop<'_>) -> Result<Command, PolicyFailure> {
        if chooses_main_action(stop) {
            let seed = u64::try_from(self.kept.len()).unwrap_or_default();
            let answered = think_once(stop, &self.hypothesis, seed);
            self.kept
                .push((stop.to_owned_stop(), format!("{stop:#?}"), answered));
        }
        self.driver.answer(stop)
    }

    fn submitted(&mut self, command: &Command, result: SubmissionKind) {
        self.driver.submitted(command, result);
    }
}

/// A copy keeps the stop as it was: answered after the match has ended, it gives what the stop
/// gave then, and its record is the stop's, with nothing the other seat holds privately.
#[test]
fn a_kept_stop_answers_as_its_stop_did_after_the_match_moves_on() {
    let decks = ["test-t-anchor", "test-t-unused"];
    let mut keeping = Keeping {
        driver: Lookahead::new(Viewer::P1, Some(assumed(decks)), 3),
        hypothesis: assumed(decks),
        kept: Vec::new(),
    };
    let (steps, _winner) = play(&mut open(decks, "kept"), &mut [&mut keeping, &mut Passive]);

    assert!(applied(&steps), "{steps:#?}");
    assert!(keeping.kept.len() > 1, "{}", keeping.kept.len());
    for (seed, (kept, shown, then)) in keeping.kept.iter().enumerate() {
        let now = think_once(
            &kept.stop(),
            &keeping.hypothesis,
            u64::try_from(seed).unwrap(),
        );
        assert!(now.1.is_some(), "no think at kept stop {seed}");
        assert_eq!(now, *then);
        let record = format!("{kept:#?}");
        assert_eq!(record, *shown);
        assert!(!record.contains("t-unused"), "{record}");
    }
}

/// Answers as the basic policy does up to its seat's first main action. There it supposes one
/// game, keeps why none was made and gives no answer.
struct Supposing {
    basic: BasicPolicy,
    hypothesis: Hypothesis,
    refused: Vec<SpeculationError>,
}

impl Strategy for Supposing {
    fn viewer(&self) -> Viewer {
        Viewer::P1
    }

    fn answer(&mut self, stop: &Stop<'_>) -> Result<Command, PolicyFailure> {
        if chooses_main_action(stop) {
            let made = stop.speculate(&self.hypothesis, 0, &mut Meter::new(0));
            self.refused.extend(made.err());
            return Err(PolicyFailure::NoSolution);
        }
        assert_unsettled(stop, &self.hypothesis, 0);
        self.basic.answer(stop)
    }

    fn submitted(&mut self, command: &Command, result: SubmissionKind) {
        self.basic.submitted(command, result);
    }
}

/// Why the first seat's first main action in `session` cannot be supposed from `hypothesis`,
/// if it cannot. Both seats answer as the basic policy does until then; `None` if the match
/// ends first.
fn refusals_in(mut session: LocalSession, hypothesis: Hypothesis) -> Option<Vec<SpeculationError>> {
    let mut seat = Supposing {
        basic: BasicPolicy::new(Viewer::P1),
        hypothesis,
        refused: Vec::new(),
    };
    let mut other = BasicPolicy::new(Viewer::P2);
    let mut latest = [None, None];
    table::absorb(&session.start(), &mut latest);
    for round in 0_u32..100 {
        let (asked, _question) = table::asked(&latest)?;
        let request = RequestId::new(format!("r{round}"));
        let consulted = if asked == Seat::P1 {
            session.consult(Seat::P1, request, &mut seat)
        } else {
            session.consult(Seat::P2, request, &mut other)
        };
        match consulted {
            Ok(consulted) => table::absorb(&consulted.deliveries, &mut latest),
            Err(failure) => {
                assert_eq!(
                    failure,
                    PolicyFailure::NoSolution,
                    "the seat gave no answer"
                );
                return Some(seat.refused);
            }
        }
    }
    None
}

/// Why the anchor seat's first main action cannot be supposed from `hypothesis`, if it cannot.
fn refusals(hypothesis: Hypothesis) -> Vec<SpeculationError> {
    let session = open(["test-t-anchor", "test-t-unused"], "refused");
    refusals_in(session, hypothesis).unwrap()
}

#[test]
fn a_hypothesis_must_admit_every_card_its_seat_knows() {
    let refused = refusals(assumed(["test-t-unused", "test-t-unused"]));
    let [SpeculationError::Unassumed(cards)] = refused.as_slice() else {
        panic!("{refused:?}");
    };
    // The refusal names the seat's own card, which the hypothesis has to add.
    assert_eq!(cards, &["t-anchor"]);
}

/// The synthetic export with its unused card reworded: the same printings under another
/// snapshot identity.
fn another_snapshot() -> PreparedBattle {
    let (mut document, programs) = published();
    let text = |pointer: &str| {
        let found = document.pointer(pointer).and_then(Value::as_str);
        found.unwrap().to_owned()
    };
    let snapshot = text("/snapshot").replace("\"text\":null", "\"text\":\"Reworded.\"");
    let digest = fixture::hex(snapshot.as_bytes());
    let mut rules: Value = serde_json::from_str(&text("/rules")).unwrap();
    *rules.pointer_mut("/input/snapshot_sha256").unwrap() = json!(digest);
    let rules = rules.to_string();
    for (pointer, value) in [
        ("/identity/rules/sha256", fixture::hex(rules.as_bytes())),
        ("/rules", rules),
        ("/references/snapshot_sha256", digest.clone()),
        ("/engine_identity/Resolved/snapshot_sha256", digest),
        ("/snapshot", snapshot),
    ] {
        *document.pointer_mut(pointer).unwrap() = json!(value);
    }
    PreparedBattle::new(&document.to_string(), &programs).unwrap()
}

/// Effects admitted against other card texts say nothing of this match's cards.
#[test]
fn a_hypothesis_of_another_snapshot_supposes_nothing() {
    let own = ["test-t-anchor"; 8];
    let foreign = another_snapshot().assume(&lists([&own, &own])).unwrap();
    assert_eq!(refusals(foreign), [SpeculationError::Foreign]);
}

/// The same card texts under another version of the rules: a hypothesis prepared from it
/// would run other rules than the match.
#[test]
fn speculation_requires_the_same_rules_even_when_card_bytes_match() {
    let (mut document, programs) = published();
    let home = PreparedBattle::new(&document.to_string(), &programs).unwrap();
    let mut rules: Value = serde_json::from_str(document["rules"].as_str().unwrap()).unwrap();
    rules["scope"]["rules_version"] = json!("synthetic-2");
    let rules = rules.to_string();
    document["identity"]["rules"]["sha256"] = json!(fixture::hex(rules.as_bytes()));
    document["rules"] = json!(rules);
    let away = PreparedBattle::new(&document.to_string(), &programs).unwrap();
    let deck = ["test-t-anchor"; 8];
    let experiment = |assets: &PreparedBattle| {
        let setup = table::setup(["test-t-anchor"; 2], "same-card-input", ["player"; 2]);
        let session = home.open(&setup.to_string()).unwrap();
        refusals_in(session, assets.assume(&lists([&deck, &deck])).unwrap()).unwrap()
    };
    assert_eq!(experiment(&home), []);
    assert_eq!(experiment(&away), [SpeculationError::Foreign]);
}

/// Two loads of the same published inputs are one version: a hypothesis prepared by one serves
/// a match the other opened.
#[test]
fn a_hypothesis_from_another_load_of_the_same_inputs_is_accepted() {
    let own = ["test-t-anchor"; 8];
    let session =
        prepared().open(&table::setup(["test-t-anchor"; 2], "reloaded", ["player"; 2]).to_string());
    let reloaded = prepared().assume(&lists([&own, &own])).unwrap();
    assert_eq!(refusals_in(session.unwrap(), reloaded).unwrap(), []);
}

#[test]
fn hidden_cards_are_dealt_from_the_assumed_list_however_short() {
    let own = ["test-t-anchor"; 8];
    let assume = |other: &[&str]| prepared().assume(&lists([&own, other]));
    // One assumed card stands for all eight the other seat hides.
    assert_eq!(refusals(assume(&["test-t-unused"]).unwrap()), []);
    // No assumed card leaves nothing to deal.
    assert_eq!(refusals(assume(&[]).unwrap()), [SpeculationError::Empty]);
    // A list is admitted like a deck: a printing outside the snapshot is refused.
    assert_eq!(
        assume(&["test-t-absent"]).err(),
        Some(LoadError::DeckPrinting)
    );
    assert_eq!(prepared().assume("[]").err(), Some(LoadError::Format));
}
