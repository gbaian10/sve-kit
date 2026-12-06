//! Fixed whole matches between synthetic decks, over the wire path a self-play run uses.

use crate::{INPUTS, note, public_cards};
use alloc::collections::BTreeMap;
use core::iter::repeat_n;
use divan::Bencher;
use serde::Deserialize;
use std::sync::LazyLock;
use sve_selfplay::arena::{Arena, Control, Setup};
use sve_selfplay::baseline::{Fixture, Pairing};
use sve_selfplay::lineup::{ListedDeck, shape};
use sve_selfplay::play::{Limits, play_setup};
use sve_selfplay::pool::Deck;

/// The matches file: decks as a deck list spells them and named matches as a baseline spells
/// them.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixed {
    decks: Vec<ListedDeck>,
    matches: BTreeMap<String, Pairing>,
}

/// Opens matches on the generated inputs through the author path.
static ARENA: LazyLock<Arena> = LazyLock::new(|| public_cards::arena(INPUTS.clone()));

/// Every fixed match by its name.
static FIXTURES: LazyLock<BTreeMap<String, Fixture>> = LazyLock::new(|| {
    let fixed: Fixed = serde_json::from_str(include_str!("matches.json")).unwrap();
    // The order a deck list is admitted in: by card number, copies together.
    let expand = |cards: &BTreeMap<String, usize>| {
        cards
            .iter()
            .flat_map(|(number, count)| repeat_n(number.clone(), *count))
            .collect::<Vec<_>>()
    };
    let mut decks = BTreeMap::new();
    for (position, listed) in fixed.decks.iter().enumerate() {
        shape(listed).unwrap();
        let deck = Deck {
            construction: listed.construction.clone(),
            main: expand(&listed.main),
            evolve: expand(&listed.evolve),
        };
        decks.insert(listed.label.clone().unwrap(), (position, deck));
    }
    fixed
        .matches
        .into_iter()
        .map(|(name, pairing)| {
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

/// The sizes of the two decks, main and evolve.
fn sizes(fixture: &Fixture) -> String {
    let [first, second] = fixture
        .setup
        .decks
        .each_ref()
        .map(|deck| format!("{}+{}", deck.main.len(), deck.evolve.len()));
    format!("decks of {first} and {second} cards")
}

/// The whole match: opening it, then every decision drawn, submitted and checked until the
/// rules end the game.
#[divan::bench(args = names(), sample_count = 10, sample_size = 1)]
fn full_match(bencher: Bencher<'_, '_>, name: &str) {
    let fixture = &FIXTURES[name];
    let limits = Limits::default();
    // Not timed: the match ends by the rules and its replay gives the same receipts and board.
    let (played, checked) = fixture.play(&ARENA, limits);
    assert!(
        checked.end == "finished" && checked.diverged.is_none(),
        "{name} ended as {}; its replay: {}",
        checked.end,
        checked.diverged.as_deref().unwrap_or("the same match")
    );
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
    bencher
        .with_inputs(|| fixture.setup.clone())
        .bench_values(|setup| play_setup(&ARENA, fixture.pairing.seed, setup, limits));
}

/// Opening alone: selecting and admitting what the two decks reach and starting the game.
#[divan::bench(args = names(), sample_count = 10, sample_size = 1)]
fn open_match(bencher: Bencher<'_, '_>, name: &str) {
    let fixture = &FIXTURES[name];
    // Not timed: the arena opens the match.
    drop((ARENA.open)(&fixture.setup).unwrap());
    note(format!("open_match {name}: {}", sizes(fixture)));
    bencher.bench(|| (ARENA.open)(&fixture.setup));
}
