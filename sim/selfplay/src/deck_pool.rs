//! A dated deck pool: the decks a schedule draws from, one deck code per line.
//!
//! The first line states the pool's date; every other line is one deck with its label, its
//! relative weight and its deck code. The date is the day whose restrictions the decks are
//! held to. A deck's leader and the cards under consideration its code may carry are not read.

use crate::code::{self, DeckCode, Entry, Format};
use crate::export::{Counted, Export, FormatRules, spelled};
use crate::lineup::{DeckList, ListedDeck, Refused};
use crate::pool::Basis;
use crate::published::Published;
use alloc::collections::{BTreeMap, BTreeSet};
use serde::Deserialize;

/// The format a pool's decks are built for, as the export names it.
const FORMAT: &str = "standard";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    date: String,
}

/// One deck of a pool.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PoolDeck {
    /// Name for schedules and reports, unique in the pool.
    pub label: String,
    /// Relative weight, at least one.
    pub weight: u64,
    /// The deck as a deck code.
    pub code: String,
}

/// A pool file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeckPool {
    /// The day the pool is dated, `YYYY-MM-DD`.
    pub date: String,
    /// Decks in file order.
    pub decks: Vec<PoolDeck>,
}

fn dated(text: &str) -> bool {
    text.len() == 10
        && text.bytes().enumerate().all(|(position, byte)| {
            if matches!(position, 4 | 7) {
                byte == b'-'
            } else {
                byte.is_ascii_digit()
            }
        })
}

/// What admitting a pool found besides its decks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Admitted {
    /// Whether the export's restriction list is known complete on the pool's date. Known
    /// restrictions are applied either way.
    pub restrictions_covered: bool,
}

impl DeckPool {
    /// Read a pool file.
    ///
    /// # Errors
    /// A line is not what the format states, the pool has no deck, or two decks share a label.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut lines = text.lines();
        let header: Header = lines
            .next()
            .ok_or_else(|| "deck pool: no date line".to_owned())
            .and_then(|line| {
                serde_json::from_str(line).map_err(|error| format!("deck pool: {error}"))
            })?;
        if !dated(&header.date) {
            return Err(format!(
                "deck pool: {} is not a YYYY-MM-DD date",
                header.date
            ));
        }
        let decks: Vec<PoolDeck> = lines
            .map(|line| serde_json::from_str(line).map_err(|error| format!("deck pool: {error}")))
            .collect::<Result<_, _>>()?;
        if decks.is_empty() {
            return Err("deck pool: the file names no deck".into());
        }
        let mut labels = BTreeSet::new();
        for deck in &decks {
            if !labels.insert(deck.label.as_str()) {
                return Err(format!("deck pool: two decks are labelled {}", deck.label));
            }
        }
        Ok(Self {
            date: header.date,
            decks,
        })
    }

    /// Admit every deck and install the pool as the arena's lineup.
    ///
    /// A deck must decode as a Standard deck of the export's region, name printings of that
    /// region with a card number, keep the restrictions in force on the pool's date, and
    /// pass the admission of a listed deck, startup included.
    ///
    /// # Errors
    /// The export has no restrictions for the format, or the decks refused, each with its
    /// reason; nothing is installed then.
    pub fn admit(&self, export: &Export, published: &mut Published) -> Result<Admitted, String> {
        let rules = export
            .rules(FORMAT)
            .ok_or_else(|| format!("deck pool: the export has no {FORMAT} restrictions"))?;
        let classes = export.class_prints(|number| published.printed_class(number));
        let mut refused = Vec::new();
        let mut listed = Vec::new();
        for deck in &self.decks {
            match self.list(deck, export, rules, &classes) {
                Ok(entry) => listed.push(entry),
                Err(reason) => refused.push(Refused {
                    label: deck.label.clone(),
                    reason,
                }),
            }
        }
        let (lineup, unplayable) = published.admit_list(DeckList { decks: listed });
        refused.extend(unplayable);
        if !refused.is_empty() {
            let reasons: Vec<String> = refused
                .iter()
                .map(|deck| format!("{} ({})", deck.label, deck.reason))
                .collect();
            return Err(format!("deck pool: refused decks: {}", reasons.join("; ")));
        }
        published.install_lineup(lineup);
        Ok(Admitted {
            restrictions_covered: rules.covers(&self.date),
        })
    }

    /// One deck as a deck list spells it, by card number.
    fn list(
        &self,
        deck: &PoolDeck,
        export: &Export,
        rules: &FormatRules,
        classes: &BTreeMap<String, BTreeSet<String>>,
    ) -> Result<ListedDeck, String> {
        let DeckCode {
            edition,
            format,
            basis,
            main,
            evolve,
            ..
        } = code::decode(&deck.code).map_err(|reason| format!("deck code: {reason}"))?;
        let region = spelled(edition);
        if edition != export.region() {
            return Err(format!(
                "edition {region} on a {} export",
                spelled(export.region())
            ));
        }
        if format != Format::Standard {
            return Err(format!("not a {FORMAT} deck"));
        }
        let construction = match basis {
            code::Basis::Title(title) => Basis::Title(title),
            code::Basis::Class(class) => {
                let mut prints = classes.get(&class).into_iter().flatten();
                match (prints.next(), prints.next()) {
                    (Some(printed), None) => Basis::Class(printed.clone()),
                    (None, _) => return Err(format!("{class} is not a class of the export")),
                    _ => return Err(format!("{class} is printed in more than one way")),
                }
            }
        };
        let mut counted = Vec::new();
        let mut section = |entries: &[Entry], in_evolve: bool| {
            let mut cards = BTreeMap::<String, usize>::new();
            for entry in entries {
                let printing = export.printing(entry.printing).ok_or_else(|| {
                    format!(
                        "{} is not a {region} printing of the export",
                        entry.printing
                    )
                })?;
                let number = printing
                    .number
                    .as_deref()
                    .ok_or_else(|| format!("printing {} has no card number", entry.printing))?;
                let name = export
                    .name(&printing.card)
                    .ok_or_else(|| format!("{number} is not in the construction index"))?;
                counted.push(Counted {
                    name,
                    evolve: in_evolve,
                    count: entry.count,
                    number,
                });
                let copies = usize::try_from(entry.count).unwrap_or(usize::MAX);
                let total = cards.entry(number.to_owned()).or_default();
                *total = total.saturating_add(copies);
            }
            Ok::<_, String>(cards)
        };
        let (main, evolve) = (section(&main, false)?, section(&evolve, true)?);
        let broken: Vec<String> = rules
            .violations(&self.date, &counted)
            .into_iter()
            .map(|violation| {
                format!(
                    "{} {}: {} where {} allowed since {}",
                    violation.code,
                    violation.numbers.join("+"),
                    violation.count,
                    violation.max,
                    violation.from
                )
            })
            .collect();
        if !broken.is_empty() {
            return Err(broken.join(", "));
        }
        Ok(ListedDeck {
            label: Some(deck.label.clone()),
            weight: deck.weight,
            construction,
            main,
            evolve,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::DeckPool;
    use crate::code::{Entry, Format, decode};
    use sve_battle_contract::Region;

    /// The pools kept in the repository, each named by its date.
    const KEPT: [(&str, &str); 1] = [(
        "2026-12-06",
        include_str!("../../../tests/ai-pools/2026-12-06.jsonl"),
    )];

    #[test]
    fn the_kept_pools_are_dated_japanese_standard_decks() {
        for (date, text) in KEPT {
            let pool = DeckPool::parse(text).unwrap();
            assert_eq!(pool.date, date);
            for deck in &pool.decks {
                let code = decode(&deck.code).unwrap();
                let size = |entries: &[Entry]| entries.iter().map(|entry| entry.count).sum::<u64>();
                assert_eq!(
                    (code.edition, code.format, size(&code.main)),
                    (Region::Jp, Format::Standard, 40),
                    "{}",
                    deck.label
                );
                assert!(
                    size(&code.evolve) <= 10 && deck.weight > 0,
                    "{}",
                    deck.label
                );
            }
        }
    }

    #[test]
    fn a_pool_file_is_a_date_line_and_one_deck_per_line() {
        let pool = DeckPool::parse(concat!(
            "{\"date\":\"2026-12-06\"}\n",
            "{\"label\":\"a\",\"weight\":3,\"code\":\"SVEK-x\"}\n",
            "{\"label\":\"b\",\"weight\":1,\"code\":\"SVEK-y\"}\n",
        ))
        .unwrap();
        assert_eq!(pool.date, "2026-12-06");
        let decks: Vec<_> = pool
            .decks
            .iter()
            .map(|deck| (deck.label.as_str(), deck.weight, deck.code.as_str()))
            .collect();
        assert_eq!(decks, [("a", 3, "SVEK-x"), ("b", 1, "SVEK-y")]);

        let refused = |text: &str| DeckPool::parse(text).unwrap_err();
        assert_eq!(refused(""), "deck pool: no date line");
        assert_eq!(
            refused("{\"date\":\"2026-12-6\"}\n"),
            "deck pool: 2026-12-6 is not a YYYY-MM-DD date"
        );
        assert_eq!(
            refused("{\"date\":\"2026-12-06\"}\n"),
            "deck pool: the file names no deck"
        );
        let deck = "{\"label\":\"a\",\"weight\":1,\"code\":\"SVEK-x\"}\n";
        assert_eq!(
            refused(&format!("{{\"date\":\"2026-12-06\"}}\n{deck}{deck}")),
            "deck pool: two decks are labelled a"
        );
        // A deck line first, and a deck that states where it came from.
        assert!(refused(deck).starts_with("deck pool: unknown field `label`"));
        let sourced = "{\"date\":\"2026-12-06\"}\n{\"label\":\"a\",\"weight\":1,\"code\":\"SVEK-x\",\"source\":\"s\"}\n";
        assert!(refused(sourced).starts_with("deck pool: unknown field `source`"));
    }
}
