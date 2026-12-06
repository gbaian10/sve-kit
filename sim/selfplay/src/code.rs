//! Deck codes: one short line naming a deck's printings and their counts.
//!
//! The web client writes them (`web/src/domain/deck/code.ts`): `SVEK-` and the base64url of
//! the code version, the edition, the deck format, the construction basis, the leader, three
//! sections of printings and the deck's name. A printing is the snapshot's permanent
//! `printing.int_id`; each section is sorted ascending and stored as deltas, each followed by
//! the copy count.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use core::slice::Iter;
use core::str::from_utf8;
use sve_battle_contract::{MAX_SAFE_INTEGER, Region};

const PREFIX: &str = "SVEK-";
const VERSION: u8 = 2;

/// The construction format a deck is built for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// Standard, in both editions.
    Standard,
    /// Crossover, Japanese only.
    Crossover,
    /// Cross Craft, English only.
    CrossCraft,
    /// Gloryfinder, in both editions.
    Gloryfinder,
}

/// What a deck is built on, as the snapshot's vocabulary codes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Basis {
    /// A class code such as `royal`.
    Class(String),
    /// A title code such as `umamusume_pretty_derby`.
    Title(String),
}

/// One printing of a deck section and how many copies of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The printing's `int_id`.
    pub printing: u64,
    /// Copies, at least one.
    pub count: u64,
}

/// A decoded deck code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeckCode {
    /// Edition of the deck.
    pub edition: Region,
    /// Format of the deck.
    pub format: Format,
    /// Construction basis.
    pub basis: Basis,
    /// The leader's printing, when the deck names one.
    pub leader: Option<u64>,
    /// Main deck, ascending by printing.
    pub main: Vec<Entry>,
    /// Evolve deck, ascending by printing.
    pub evolve: Vec<Entry>,
    /// Cards under consideration; never part of the deck.
    pub side: Vec<Entry>,
    /// The deck's name; may be empty.
    pub name: String,
}

struct Reader<'bytes> {
    bytes: Iter<'bytes, u8>,
}

impl Reader<'_> {
    fn byte(&mut self) -> Result<u8, String> {
        self.bytes.next().copied().ok_or_else(|| "truncated".into())
    }

    /// Low seven bits first; the web client reads numbers up to its safe integer range.
    fn varint(&mut self) -> Result<u64, String> {
        let mut value = 0_u64;
        let mut shift = 0_u32;
        loop {
            let next = self.byte()?;
            let part = u64::from(next & 0x7f);
            // The web decoder's scale becomes infinite at bit 1024, even for a zero group.
            if shift >= 1024 {
                return Err("integer too large".into());
            }
            if part != 0 {
                value = part
                    .checked_shl(shift)
                    .filter(|shifted| shifted.checked_shr(shift) == Some(part))
                    .and_then(|shifted| value.checked_add(shifted))
                    .filter(|sum| *sum <= MAX_SAFE_INTEGER)
                    .ok_or("integer too large")?;
            }
            if next < 0x80 {
                return Ok(value);
            }
            shift = shift.saturating_add(7);
        }
    }

    fn text(&mut self, length: Option<u64>) -> Result<String, String> {
        let rest = self.bytes.as_slice();
        let taken = match length {
            None => rest,
            Some(length) => usize::try_from(length)
                .ok()
                .and_then(|length| rest.get(..length))
                .ok_or("truncated")?,
        };
        self.bytes = rest.get(taken.len()..).unwrap_or_default().iter();
        let text = from_utf8(taken).map_err(|_error| "not UTF-8")?;
        // The web decoder drops a leading byte order mark.
        Ok(text.strip_prefix('\u{feff}').unwrap_or(text).to_owned())
    }

    fn section(&mut self) -> Result<Vec<Entry>, String> {
        let mut entries = Vec::new();
        let mut previous = 0_u64;
        for _ in 0..self.varint()? {
            let next = previous
                .checked_add(self.varint()?)
                .filter(|next| *next != previous && *next <= MAX_SAFE_INTEGER);
            let count = self.varint()?;
            let (Some(printing), true) = (next, count > 0) else {
                return Err("bad card entry".into());
            };
            entries.push(Entry { printing, count });
            previous = printing;
        }
        Ok(entries)
    }
}

/// Read a deck code back; anything malformed is an error, never a partial deck.
///
/// # Errors
/// What makes the text not a deck code of the version this build reads.
pub fn decode(code: &str) -> Result<DeckCode, String> {
    let body = code.strip_prefix(PREFIX).ok_or("not a deck code")?;
    let bytes = URL_SAFE_NO_PAD
        .decode(body)
        .map_err(|_error| "not base64url")?;
    let mut reader = Reader {
        bytes: bytes.iter(),
    };
    if reader.byte()? != VERSION {
        return Err("unknown code version".into());
    }
    let header = [reader.byte()?, reader.byte()?, reader.byte()?];
    let (edition, kind) = match header {
        [0, _, kind @ 0..=1] => (Region::Jp, kind),
        [1, _, kind @ 0..=1] => (Region::En, kind),
        _ => return Err("bad header".into()),
    };
    let format = match (edition, header) {
        (_, [_, 0, _]) => Format::Standard,
        (Region::Jp, [_, 1, _]) => Format::Crossover,
        (Region::En, [_, 2, _]) => Format::CrossCraft,
        (_, [_, 3, _]) => Format::Gloryfinder,
        _ => return Err("format of another edition".into()),
    };
    let length = reader.varint()?;
    let basis = reader.text(Some(length))?;
    let leader = reader.varint()?;
    Ok(DeckCode {
        edition,
        format,
        basis: if kind == 1 {
            Basis::Title(basis)
        } else {
            Basis::Class(basis)
        },
        leader: (leader != 0).then_some(leader),
        main: reader.section()?,
        evolve: reader.section()?,
        side: reader.section()?,
        name: reader.text(None)?,
    })
}

#[cfg(test)]
mod tests {
    use super::{Basis, DeckCode, Entry, Format, decode};
    use base64::Engine as _;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use sve_battle_contract::{MAX_SAFE_INTEGER, Region};

    fn entries(pairs: &[(u64, u64)]) -> Vec<Entry> {
        pairs
            .iter()
            .map(|&(printing, count)| Entry { printing, count })
            .collect()
    }

    fn coded(bytes: &[u8]) -> String {
        format!("SVEK-{}", URL_SAFE_NO_PAD.encode(bytes))
    }

    /// Both codes were written by the web encoder for the decks of its own tests.
    #[test]
    fn codes_the_web_client_writes_are_read_back() {
        assert_eq!(
            decode("SVEK-AgABAANlbGahnAEDhp0BAgMDv78CAQHonQEDAcyeAQHnsr7pnYgg5b-r5pS7IEJQMTk"),
            Ok(DeckCode {
                edition: Region::Jp,
                format: Format::Crossover,
                basis: Basis::Class("elf".into()),
                leader: Some(20_001),
                main: entries(&[(20_102, 2), (20_105, 3), (61_000, 1)]),
                evolve: entries(&[(20_200, 3)]),
                side: entries(&[(20_300, 1)]),
                name: "精靈 快攻 BP19".into(),
            })
        );
        assert_eq!(
            decode("SVEK-AgECARZ1bWFtdXN1bWVfcHJldHR5X2RlcmJ5AAHh1AMDAAA"),
            Ok(DeckCode {
                edition: Region::En,
                format: Format::CrossCraft,
                basis: Basis::Title("umamusume_pretty_derby".into()),
                leader: None,
                main: entries(&[(60_001, 3)]),
                evolve: Vec::new(),
                side: Vec::new(),
                name: String::new(),
            })
        );
    }

    /// The cases the web decoder refuses, byte for byte where its test builds them by hand.
    #[test]
    fn malformed_codes_are_refused_whole() {
        let refused = |code: &str| decode(code).unwrap_err();
        assert_eq!(refused("ABC"), "not a deck code");
        assert_eq!(refused("SVEK-***"), "not base64url");
        assert_eq!(
            refused(&coded(&[1, 0, 0, 1, 0x61, 0, 0, 0, 0])),
            "unknown code version"
        );
        // Cross Craft in a Japanese deck, Crossover in an English one, and no format at all.
        for header in [[2, 0, 2, 0], [2, 1, 1, 0], [2, 1, 9, 0]] {
            let code = coded(&[header.as_slice(), &[1, 0x61, 0, 0, 0, 0]].concat());
            assert_eq!(refused(&code), "format of another edition");
        }
        assert_eq!(
            refused(&coded(&[2, 2, 0, 0, 1, 0x61, 0, 0, 0, 0])),
            "bad header"
        );
        assert_eq!(
            refused(&coded(&[2, 0, 0, 2, 1, 0x61, 0, 0, 0, 0])),
            "bad header"
        );
        // A code cut short inside its header, and a basis longer than what is left.
        assert_eq!(refused(&coded(&[2, 0, 0])), "truncated");
        assert_eq!(refused(&coded(&[2, 0, 0, 0, 9, 0x61])), "truncated");
        // A section that announces more printings than it holds, and a name that is not text.
        assert_eq!(
            refused(&coded(&[2, 0, 0, 0, 1, 0x61, 0, 2, 5, 1])),
            "truncated"
        );
        assert_eq!(
            refused(&coded(&[2, 0, 0, 0, 1, 0x61, 0, 0, 0, 0, 0xff])),
            "not UTF-8"
        );
        let main = |card: &[u8]| coded(&[&[2, 0, 0, 0, 1, 0x61, 0, 1], card, &[0, 0]].concat());
        // 2^53 + 1 as one number, and two printings that add up beyond the same range.
        assert_eq!(
            refused(&main(&[0x81, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x10, 1])),
            "integer too large"
        );
        let big = [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x0f];
        let two = [big.as_slice(), &[1], &big, &[1]].concat();
        let overflowing = coded(&[&[2, 0, 0, 0, 1, 0x61, 0, 2], two.as_slice(), &[0, 0]].concat());
        assert_eq!(refused(&overflowing), "bad card entry");
        // The same printing twice, and a printing without a copy.
        assert_eq!(refused(&main(&[0, 1])), "bad card entry");
        assert_eq!(refused(&main(&[5, 0])), "bad card entry");
    }

    #[test]
    fn the_largest_number_the_web_client_reads_is_read() {
        let largest = [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x0f];
        let code = coded(&[&[2, 0, 3, 1, 0], largest.as_slice(), &[0, 0, 0]].concat());
        let deck = decode(&code).unwrap();
        assert_eq!(deck.leader, Some(MAX_SAFE_INTEGER));
        assert_eq!(deck.format, Format::Gloryfinder);
        assert_eq!(deck.basis, Basis::Title(String::new()));
        // A longer spelling of a small number is still that number, as in the web client.
        let padded = coded(&[
            2, 0, 0, 0, 0, 0x85, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0, 0, 0, 0,
        ]);
        assert_eq!(decode(&padded).unwrap().leader, Some(5));
        let infinite_scale = [&[2, 0, 0, 0, 0][..], &[0x80; 147], &[0, 0, 0, 0]].concat();
        assert_eq!(
            decode(&coded(&infinite_scale)).unwrap_err(),
            "integer too large"
        );
    }
}
