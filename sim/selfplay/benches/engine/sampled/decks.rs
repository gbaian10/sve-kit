//! Resolve the pool's deck codes through the public printing registry.

use super::super::{INPUTS, matches::ARENA};
use alloc::collections::{BTreeMap, BTreeSet};
use core::iter::repeat_n;
use serde::Deserialize;
use std::env::var_os;
use std::fs::read_to_string;
use std::io::{Write as _, stderr};
use sve_battle_contract::{Region, Seat};
use sve_selfplay::arena::{Control, Setup};
use sve_selfplay::code::{self, Entry, Format};
use sve_selfplay::deck_pool::DeckPool;
use sve_selfplay::pool::{Basis, Deck};

const POOL: &str = include_str!("../../../../../tests/ai-pools/2026-12-06.jsonl");

#[derive(Deserialize)]
struct Printing {
    number: String,
    card: String,
    faces: Vec<(u64, String)>,
}

pub(super) struct PooledDeck {
    pub(super) index: usize,
    pub(super) weight: u64,
    pub(super) deck: Deck,
}

fn construction(basis: code::Basis) -> Option<Basis> {
    let code = match basis {
        code::Basis::Class(code) => code,
        code::Basis::Title(title) => return Some(Basis::Title(title)),
    };
    let printed = match code.as_str() {
        "elf" => "エルフ",
        "royal" => "ロイヤル",
        "witch" => "ウィッチ",
        "dragon" => "ドラゴン",
        "nightmare" => "ナイトメア",
        "bishop" => "ビショップ",
        _ => return None,
    };
    Some(Basis::Class(printed.to_owned()))
}

pub(super) fn setup(decks: [Deck; 2], seed: u64, first_chooser: Seat) -> Setup {
    Setup {
        decks,
        first_chooser,
        seed: seed.to_string(),
        control: [Control::Player; 2],
        max_submissions: 0,
    }
}

pub(super) fn load() -> Vec<PooledDeck> {
    let source = var_os("SVE_BENCH_PRINTINGS").unwrap();
    let printings: BTreeMap<u64, Printing> =
        serde_json::from_str(&read_to_string(source).unwrap()).unwrap();
    let programmed: BTreeSet<_> = INPUTS.selection["authors"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|entry| entry.pointer("/input/card_no")?.as_str())
        .collect();
    let mut equivalents = BTreeMap::<_, &str>::new();
    for printing in printings.values() {
        if programmed.contains(printing.number.as_str()) {
            let candidate = printing.number.as_str();
            equivalents
                .entry((&printing.card, &printing.faces))
                .and_modify(|found| *found = (*found).min(candidate))
                .or_insert(candidate);
        }
    }
    let numbers: BTreeMap<_, _> = printings
        .iter()
        .map(|(&index, printing)| {
            let number = printing.number.as_str();
            let equivalent = equivalents.get(&(&printing.card, &printing.faces)).copied();
            let selected = if programmed.contains(number) {
                number
            } else {
                equivalent.unwrap_or(number)
            };
            (index, selected)
        })
        .collect();
    let pool = DeckPool::parse(POOL).unwrap();
    let expand = |entries: &[Entry]| {
        let mut cards = Vec::new();
        for entry in entries {
            let number = numbers.get(&entry.printing)?;
            cards.extend(repeat_n(
                (*number).to_owned(),
                usize::try_from(entry.count).unwrap(),
            ));
        }
        cards.sort_unstable();
        Some(cards)
    };
    pool.codes()
        .enumerate()
        .filter_map(|(index, (label, weight, code))| {
            let code = code::decode(code).unwrap();
            assert_eq!(
                (code.edition, code.format),
                (Region::Jp, Format::Standard),
                "pool deck {index} changed edition or format"
            );
            let deck = Deck {
                construction: construction(code.basis).unwrap(),
                main: expand(&code.main).unwrap(),
                evolve: expand(&code.evolve).unwrap(),
            };
            let check = setup([deck.clone(), deck.clone()], 0, Seat::P1);
            if (ARENA.open)(&check).is_err()
                || (ARENA.assume.as_ref().unwrap())(&check.decks).is_err()
            {
                writeln!(
                    stderr().lock(),
                    "sampled: pool deck {index} ({label}) is not playable on the public inputs"
                )
                .unwrap();
                return None;
            }
            Some(PooledDeck {
                index,
                weight,
                deck,
            })
        })
        .collect()
}
