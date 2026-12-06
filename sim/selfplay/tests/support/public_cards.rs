//! The arena over the generated public card inputs: real cards through the author path.
//!
//! The including target declares the host `fixture` and the engine `rule_fixtures` beside it.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "Missing or malformed generated inputs invalidate the callers."
)]

extern crate alloc;

use super::{fixture, rule_fixtures};
use alloc::collections::BTreeSet;
use serde_json::Value;
use std::env::var_os;
use std::fs::read_to_string;
use std::path::PathBuf;
use std::sync::OnceLock;
use sve_battle_contract::Seat;
use sve_battle_host::{LocalSession, SeatControl};
use sve_engine::battle::BattleReferences;
use sve_engine::catalog::{CurrentSelectionLoader, EngineIdentityInput};
use sve_engine::game::Game;
use sve_engine::game::player::{DeckConstruction, PlayerDeck, StrictStartError, Viewer};
use sve_engine::host::HostLimits;
use sve_selfplay::arena::{Arena, Setup};
use sve_selfplay::pool::{Basis, Deck, PoolCard, Pools};

/// The generated author-test inputs and the rules bound to them, as the host tests load them.
#[derive(Clone)]
pub(crate) struct Inputs {
    /// Card snapshot, one record a line.
    pub(crate) snapshot: String,
    /// Keyword registry.
    pub(crate) keywords: String,
    /// Current selection of author inputs.
    pub(crate) selection: Value,
    /// Engine rules bound to the snapshot, with resolved identities.
    pub(crate) rules: String,
    /// The identities the rules resolve against.
    pub(crate) identity: EngineIdentityInput,
}

/// Read the generated inputs the test wrapper names and bind the repository's rules to them.
pub(crate) fn inputs() -> Inputs {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let snapshot = read_to_string(var_os("SVE_TEST_SNAPSHOT").unwrap()).unwrap();
    let selection = read_to_string(var_os("SVE_TEST_CURRENT_SELECTION").unwrap()).unwrap();
    let keywords = read_to_string(root.join("authored/rules/keyword-registry.yaml")).unwrap();
    let mut rules: Value = serde_saphyr::from_str(
        &read_to_string(root.join("authored/rules/engine/index.yaml")).unwrap(),
    )
    .unwrap();
    rules
        .pointer_mut("/input")
        .and_then(Value::as_object_mut)
        .unwrap()
        .insert(
            "snapshot_sha256".into(),
            Value::String(fixture::hex(snapshot.as_bytes())),
        );
    let (rules, identity) = rule_fixtures::resolved(&snapshot, &rules.to_string()).unwrap();
    Inputs {
        selection: serde_json::from_str(&selection).unwrap(),
        snapshot,
        keywords,
        rules,
        identity,
    }
}

/// Class pools over every card with an accepted author, one printing per card.
fn cards(snapshot: &str, selection: &Value) -> Vec<PoolCard> {
    let authored: BTreeSet<&str> = selection["authors"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|author| author.pointer("/input/card_no")?.as_str())
        .collect();
    snapshot
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|record| {
            let number = record["number"].as_str()?.to_owned();
            let face = &record["faces"][0];
            let kind = face["card_type"].as_str()?;
            let deck_card = ["フォロワー", "スペル", "アミュレット"]
                .iter()
                .any(|base| kind.contains(base))
                && !kind.contains("トークン");
            (deck_card && authored.contains(number.as_str())).then(|| PoolCard {
                reference: number.clone(),
                name: face["name"].as_str().unwrap_or(&number).to_owned(),
                class: face["card_class"].as_str().map(str::to_owned),
                // Class construction only: title decks open with their own procedures.
                title: None,
                evolve: kind.contains("エボルヴ") || kind.contains("アドバンス"),
                start_amulet: false,
                number,
            })
        })
        .collect()
}

/// Every deck reference is the card's own number; opening selects what the two decks reach.
pub(crate) fn arena(inputs: Inputs) -> Arena {
    let Inputs {
        snapshot,
        keywords,
        selection,
        rules,
        identity,
    } = inputs;
    let pool = cards(&snapshot, &selection);
    let printings = pool
        .iter()
        .map(|card| (card.reference.clone(), format!("test-{}", card.number)))
        .collect();
    let numbers = snapshot
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|record| record["number"].as_str().map(str::to_owned))
        .map(|number| (format!("test-{number}"), number))
        .collect();
    let loader = CurrentSelectionLoader::new().unwrap();
    // Every match has the same snapshot faces, so bind their synthetic IDs just once.
    let references = OnceLock::new();
    Arena {
        open: Box::new(move |setup: &Setup| {
            let deck = |deck: &Deck| PlayerDeck {
                construction: match &deck.construction {
                    Basis::Class(class) => DeckConstruction::Class(class.clone()),
                    Basis::Title(title) => DeckConstruction::Title(title.clone()),
                },
                main: deck.main.clone(),
                evolve: deck.evolve.clone(),
            };
            let decks = [deck(&setup.decks[0]), deck(&setup.decks[1])];
            let selected = Game::select_player_decks(
                &loader,
                &snapshot,
                &keywords,
                &selection,
                Some((&rules, &identity)),
                &decks,
            )
            .map_err(|error| error.to_string())?;
            let references = references
                .get_or_init(|| {
                    BattleReferences::new(&selected.catalogue, fixture::references(&snapshot))
                        .map_err(|error| error.to_string())
                })
                .clone()?;
            let chooser = match setup.first_chooser {
                Seat::P1 => Viewer::P1,
                Seat::P2 => Viewer::P2,
            };
            let game = Game::start_player_game(selected, decks, chooser, &setup.seed).map_err(
                |error| match error {
                    // The stage code that makes the run rebuild the decks with single copies.
                    StrictStartError::Admission(_) => "match".to_owned(),
                    error @ StrictStartError::OpeningHand(_) => error.to_string(),
                    StrictStartError::Initialization(fault) => fault.to_string(),
                },
            )?;
            Ok(LocalSession::new(
                game,
                references,
                fixture::identity("", ""),
                [SeatControl::Player, SeatControl::Player],
                HostLimits::default(),
            ))
        }),
        pools: Pools::new(pool, &BTreeSet::new()),
        lineup: None,
        printings,
        numbers,
    }
}
