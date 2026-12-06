//! Fixed whole matches between synthetic decks, over the wire path a self-play run uses.

use crate::measure::Samples;
use crate::{INPUTS, fixture::hex, note, public_cards};
use alloc::collections::BTreeMap;
use core::iter::repeat_n;
use divan::Bencher;
use serde::Deserialize;
use std::sync::LazyLock;
use std::{fs, path::Path};
use sve_battle_contract::{RequestId, Submit};
use sve_battle_host::Delivery;
use sve_engine::game::View;
use sve_selfplay::arena::{Arena, Control, Setup};
use sve_selfplay::baseline::{Fixture, Pairing};
use sve_selfplay::lineup::{ListedDeck, shape};
use sve_selfplay::play::{Limits, Validation, play_setup_with_validation};
use sve_selfplay::pool::Deck;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixed {
    decks: Vec<ListedDeck>,
    matches: BTreeMap<String, Pairing>,
}

pub(super) static ARENA: LazyLock<Arena> = LazyLock::new(|| public_cards::arena(INPUTS.clone()));

pub(super) static FIXTURES: LazyLock<BTreeMap<String, Fixture>> = LazyLock::new(|| {
    let fixed: Fixed = serde_json::from_str(include_str!("matches.json")).unwrap();
    assert!(!fixed.matches.is_empty(), "matches.json names no matches");
    // The seed must see the same deck order as Published::admit.
    let expand = |cards: &BTreeMap<String, usize>| {
        cards
            .iter()
            .flat_map(|(number, count)| repeat_n(number.clone(), *count))
            .collect::<Vec<_>>()
    };
    let mut decks = BTreeMap::new();
    for (position, listed) in fixed.decks.into_iter().enumerate() {
        shape(&listed).unwrap();
        let deck = Deck {
            construction: listed.construction,
            main: expand(&listed.main),
            evolve: expand(&listed.evolve),
        };
        let label = listed.label.unwrap();
        assert!(
            decks.insert(label.clone(), (position, deck)).is_none(),
            "matches.json repeats deck label {label}"
        );
    }
    fixed
        .matches
        .into_iter()
        .map(|(name, pairing)| {
            // The timed samples call `play_setup`, which seats no strategy.
            assert!(
                pairing.strategies.is_none(),
                "matches.json seats strategies for {name}, which the timed match would not consult"
            );
            let [first, second] = pairing.decks.each_ref().map(|label| &decks[label]);
            let setup = Setup {
                decks: [first.1.clone(), second.1.clone()],
                first_chooser: pairing.first_chooser,
                seed: pairing.seed.to_string(),
                control: [Control::Player, Control::Player],
                max_submissions: 0,
            };
            let fixture = Fixture {
                listed: [first.0, second.0],
                pairing,
                setup,
            };
            (name, fixture)
        })
        .collect()
});

fn names() -> impl Iterator<Item = &'static str> {
    FIXTURES.keys().map(String::as_str)
}

fn sizes(fixture: &Fixture) -> String {
    let [first, second] = fixture
        .setup
        .decks
        .each_ref()
        .map(|deck| format!("{}+{}", deck.main.len(), deck.evolve.len()));
    format!("decks of {first} and {second} cards")
}

#[divan::bench(args = names(), sample_count = 10, sample_size = 1)]
fn full_match(bencher: Bencher<'_, '_>, name: &str) {
    measure(name, Samples::Divan(bencher));
}

pub(super) fn measure(name: &str, samples: Samples<'_, '_>) {
    let fixture = &FIXTURES[name];
    let limits = Limits::default();
    let (played, checked) = fixture.play(&ARENA, limits);
    assert_eq!(
        checked.end, "finished",
        "{name} did not finish by the rules"
    );
    assert_eq!(checked.diverged, None, "{name} replay diverged");
    let play_typed = |setup| {
        play_setup_with_validation(
            &ARENA,
            fixture.pairing.seed,
            setup,
            limits,
            Validation::Skip,
        )
    };
    let typed = play_typed(fixture.setup.clone());
    assert!(typed.record == played.record, "{name} submissions diverged");
    assert!(typed.end == played.end, "{name} outcome diverged");
    assert_eq!(
        typed.board_sha256, played.board_sha256,
        "{name} board diverged"
    );
    drop(typed);
    let events = played
        .costs
        .iter()
        .map(|cost| cost.events)
        .fold(0_usize, usize::saturating_add);
    note(format!(
        "full_match {name}: {} turns, {} submissions, {events} events; {}",
        checked.turns,
        checked.decisions,
        sizes(fixture)
    ));
    samples.run(|| fixture.setup.clone(), play_typed);
}

#[divan::bench(args = names(), sample_count = 10, sample_size = 1)]
fn open_match(bencher: Bencher<'_, '_>, name: &str) {
    let fixture = &FIXTURES[name];
    drop((ARENA.open)(&fixture.setup).unwrap());
    note(format!("open_match {name}: {}", sizes(fixture)));
    bencher.bench(|| (ARENA.open)(&fixture.setup));
}

pub(super) fn verify(folder: &Path) {
    for (name, fixture) in FIXTURES.iter() {
        let (played, checked) = fixture.play(&ARENA, Limits::default());
        assert_eq!(checked.end, "finished", "{name} did not finish");
        assert_eq!(checked.diverged, None, "{name} replay diverged");
        let record = &played.record;
        let mut session = (ARENA.open)(&record.setup).unwrap();
        let mut wire = Vec::new();
        let mut frame = |deliveries: Vec<Delivery>| {
            for delivery in deliveries {
                let bytes = serde_json::to_vec(&delivery).unwrap();
                wire.extend(u64::try_from(bytes.len()).unwrap().to_le_bytes());
                wire.extend(bytes);
            }
        };
        frame(session.start());
        for (index, step) in record.steps.iter().enumerate() {
            frame(session.submit(
                step.seat,
                &Submit {
                    request_id: RequestId::new(format!("r{index}")),
                    command: step.command.clone(),
                },
            ));
        }
        let bytes = serde_json::to_vec(record).unwrap();
        // Game::digest refuses games with loaded cards; the referee projection is the full board.
        let terminal =
            hex(&serde_json::to_vec(&session.game().projection(View::Referee).unwrap()).unwrap());
        fs::write(folder.join(format!("{name}.record.json")), &bytes).unwrap();
        fs::write(folder.join(format!("{name}.wire.bin")), &wire).unwrap();
        fs::write(
            folder.join(format!("{name}.board.sha256")),
            terminal.as_bytes(),
        )
        .unwrap();
        note(format!(
            "{name} record={} wire={} board={terminal} viewed_board={}",
            hex(&bytes),
            hex(&wire),
            played.board_sha256
        ));
    }
}
