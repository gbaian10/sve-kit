//! What a public export states beyond the battle inputs: the permanent printing numbers deck
//! codes are written in, whether decks may use each printing, and the construction
//! restrictions of its region.
//!
//! All are read from the export root the inputs were composed from and bound to the same
//! snapshot manifest. Of the deck construction check (`docs/sim/deck-construction.md`) only
//! the restrictions of §5 are applied here; a deck's base construction is checked when it is
//! admitted to an arena.

use crate::arena::sha256;
use alloc::collections::{BTreeMap, BTreeSet};
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::Value;
use std::fs::read_to_string;
use std::path::Path;
use sve_battle_contract::{Identity, Region};

/// The deck section a restriction member counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// The main deck.
    Main,
    /// The evolve deck.
    Evolve,
    /// Both decks together.
    All,
}

/// What a restriction limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Limit {
    /// Copies of the member names together.
    CopyLimit,
    /// Different options among the member names present.
    ChoiceGroup,
}

/// One restriction of a format, in force from `from` until the day before `until`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Restriction {
    /// Permanent identifier of the restriction.
    pub id: String,
    /// What is limited.
    pub kind: Limit,
    /// First day in force, `YYYY-MM-DD`.
    pub from: String,
    /// First day no longer in force.
    pub until: Option<String>,
    /// Copies allowed by a copy limit; zero bans the names.
    pub max: Option<u64>,
    /// Options allowed by a choice group.
    pub max_groups: Option<u64>,
    /// Construction name, the section counted and the option the name belongs to.
    pub members: Vec<(u64, Scope, u64)>,
}

/// The restrictions of one format and the days their list is known complete.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FormatRules {
    /// Date ranges, each up to the day before its end.
    pub coverage: Vec<(String, Option<String>)>,
    /// Every restriction the export knows, past and future ones included.
    pub restrictions: Vec<Restriction>,
}

/// One deck entry as restrictions count it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Counted<'deck> {
    /// Construction name of the card.
    pub name: u64,
    /// Whether the entry is in the evolve deck.
    pub evolve: bool,
    /// Copies.
    pub count: u64,
    /// Card number, to name the entry in a violation.
    pub number: &'deck str,
}

/// A restriction a deck breaks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    /// `banned`, `restricted` or `choiceRestricted`, as the construction spec names them.
    pub code: &'static str,
    /// Card numbers counted, sorted.
    pub numbers: Vec<String>,
    /// Copies or options found.
    pub count: u64,
    /// Copies or options allowed.
    pub max: u64,
    /// First day the restriction is in force.
    pub from: String,
}

fn in_force(date: &str, from: &str, until: Option<&str>) -> bool {
    // `YYYY-MM-DD` dates order as text.
    from <= date && until.is_none_or(|end| date < end)
}

impl FormatRules {
    /// Whether the restriction list is known complete on `date`.
    #[must_use]
    pub fn covers(&self, date: &str) -> bool {
        self.coverage
            .iter()
            .any(|(from, until)| in_force(date, from, until.as_deref()))
    }

    /// The restrictions in force on `date` that the entries break.
    #[must_use]
    pub fn violations(&self, date: &str, entries: &[Counted<'_>]) -> Vec<Violation> {
        let mut found = Vec::new();
        for restriction in &self.restrictions {
            if !in_force(date, &restriction.from, restriction.until.as_deref()) {
                continue;
            }
            let mut numbers = BTreeSet::new();
            let mut options = BTreeSet::new();
            let mut copies = 0_u64;
            for &(name, scope, option) in &restriction.members {
                let counted = entries.iter().filter(|entry| {
                    entry.name == name
                        && match scope {
                            Scope::Main => !entry.evolve,
                            Scope::Evolve => entry.evolve,
                            Scope::All => true,
                        }
                });
                for entry in counted {
                    numbers.insert(entry.number.to_owned());
                    options.insert(option);
                    copies = copies.saturating_add(entry.count);
                }
            }
            let (code, count, max) = match restriction.kind {
                Limit::CopyLimit => {
                    let max = restriction.max.unwrap_or(0);
                    let code = if max == 0 { "banned" } else { "restricted" };
                    (code, copies, max)
                }
                Limit::ChoiceGroup => (
                    "choiceRestricted",
                    u64::try_from(options.len()).unwrap_or(u64::MAX),
                    restriction.max_groups.unwrap_or(0),
                ),
            };
            if count > max {
                found.push(Violation {
                    code,
                    numbers: numbers.into_iter().collect(),
                    count,
                    max,
                    from: restriction.from.clone(),
                });
            }
        }
        found
    }
}

/// One printing of the export's region.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Printing {
    /// Permanent identifier of the card it prints.
    pub card: String,
    /// Card number; absent for a printing without one.
    pub number: Option<String>,
    /// Whether decks of the region may use this printing, whatever the card's others allow.
    pub available: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Card {
    name: u64,
    class: Option<String>,
}

/// The printings and construction facts of one region of a public export.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Export {
    region: Region,
    printings: BTreeMap<u64, Printing>,
    cards: BTreeMap<String, Card>,
    formats: BTreeMap<String, FormatRules>,
}

#[derive(Deserialize)]
struct Manifest {
    format_version: String,
    data_version: String,
    files: Vec<Descriptor>,
}

#[derive(Deserialize)]
struct Descriptor {
    key: String,
    path: String,
    sha256: String,
    purpose: String,
    region: Option<Region>,
}

/// One printing of the locator: card number, `int_id`, card number state and file.
type Listed = (String, u64, u8, u64);

/// One card of the locator: card, home file and its printings.
type Located = (String, u64, Vec<Listed>);

/// The card-number locator of the transport contract, §2.1.
#[derive(Deserialize)]
struct Locator {
    format_version: String,
    region: Region,
    file_keys: Vec<String>,
    cards: Vec<Located>,
}

/// A fragment of a text container: owner, partition, segment, base and rows.
type Fragment = (IgnoredAny, String, IgnoredAny, IgnoredAny, Vec<Vec<Value>>);

#[derive(Deserialize)]
struct Tables {
    #[serde(default)]
    printing: Vec<Fragment>,
}

/// A text container of the transport contract, §4, of which only the printings are read.
#[derive(Deserialize)]
struct Container {
    format_version: String,
    tables: Tables,
}

struct PrintingLocation<'text> {
    file: &'text str,
    card: &'text str,
    number: &'text str,
    state: &'static str,
}

impl Locator {
    fn by_printing(&self, key: &str) -> Result<BTreeMap<u64, PrintingLocation<'_>>, String> {
        if !self.file_keys.is_sorted_by(|left, right| left < right)
            || !self.cards.is_sorted_by(|left, right| left.0 < right.0)
        {
            return Err(format!("{key}: file keys or cards are not in unique order"));
        }
        let mut found = BTreeMap::new();
        for (card, _, listed) in &self.cards {
            if !listed.is_sorted_by(|left, right| left.1 <= right.1) {
                return Err(format!("{key}: printings of {card} are out of order"));
            }
            for (number, int, state, position) in listed {
                let file = usize::try_from(*position)
                    .ok()
                    .and_then(|index| self.file_keys.get(index))
                    .ok_or_else(|| format!("{key}: no file key at {position}"))?;
                let state = match state {
                    0 => "official",
                    1 => "provisional",
                    2 => "none",
                    _ => return Err(format!("{key}: unknown card number state {state}")),
                };
                let location = PrintingLocation {
                    file,
                    card,
                    number,
                    state,
                };
                if found.insert(*int, location).is_some() {
                    return Err(format!("{key}: printing {int} is listed twice"));
                }
            }
        }
        Ok(found)
    }
}

#[derive(Deserialize)]
struct Bound {
    data_version: String,
    manifest_sha256: String,
}

#[derive(Deserialize)]
struct Columns {
    id: Vec<String>,
    name: Vec<u64>,
    class: Vec<i64>,
}

/// The construction index, `docs/schema/export/construction-index.md`.
#[derive(Deserialize)]
struct Index {
    construction_index_format: u64,
    region: String,
    snapshot: Bound,
    classes: Vec<String>,
    cards: Columns,
    formats: BTreeMap<String, FormatRules>,
}

/// The snapshot format read, registered exactly as the transport contract requires: the
/// version of the manifest and the version its card-number locator and text containers carry.
const MANIFEST_FORMATS: [&str; 2] = ["4.2.0", "4.3.0"];
const TEXT_FORMAT: &str = "4.1.0";

/// A region as the export's paths and files spell it.
pub(crate) const fn spelled(region: Region) -> &'static str {
    match region {
        Region::Jp => "jp",
        Region::En => "en",
    }
}

fn read(path: &Path) -> Result<String, String> {
    read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))
}

fn parse<'text, T>(text: &'text str, name: &str) -> Result<T, String>
where
    T: Deserialize<'text>,
{
    serde_json::from_str(text).map_err(|error| format!("{name}: {error}"))
}

/// The text of a file of the manifest, which must be the content the manifest states.
fn named(root: &Path, file: &Descriptor) -> Result<String, String> {
    let text = read(&root.join(&file.path))?;
    if format!("sha256:{}", sha256(&text)) != file.sha256 {
        return Err(format!("{}: not the file the manifest names", file.path));
    }
    Ok(text)
}

fn printing_rows(
    root: &Path,
    file: &Descriptor,
) -> Result<impl Iterator<Item = Vec<Value>>, String> {
    let container: Container = parse(&named(root, file)?, &file.key)?;
    if container.format_version != TEXT_FORMAT {
        return Err(format!("{}: unknown snapshot format", file.key));
    }
    Ok(container
        .tables
        .printing
        .into_iter()
        .filter(|(_, partition, _, _, _)| partition == "bootstrap")
        .flat_map(|(_, _, _, _, rows)| rows))
}

fn printings(
    root: &Path,
    manifest: &Manifest,
    locator: &Locator,
    key: &str,
) -> Result<BTreeMap<u64, Printing>, String> {
    let mut locations = locator.by_printing(key)?;
    let mut printings = BTreeMap::new();
    // Start from the manifest so a locator that omits a whole printing file is detected too.
    for file in manifest.files.iter().filter(|file| {
        file.region == Some(locator.region) && matches!(file.purpose.as_str(), "catalog" | "print")
    }) {
        for row in printing_rows(root, file)? {
            // Column positions are fixed by printing_bootstrap in the 4.1.0 payload schema.
            let (Some(int), Some(available), 31) = (
                row.get(15).and_then(Value::as_u64),
                row.get(16).and_then(Value::as_bool),
                row.len(),
            ) else {
                return Err(format!(
                    "{}: a printing row is not of the format read",
                    file.key
                ));
            };
            let Some(location) = locations.remove(&int) else {
                return Err(format!(
                    "{key}: printing {int} has a duplicate or unlisted bootstrap row"
                ));
            };
            if location.file != file.key
                || [1, 2, 3, 4].map(|i| row.get(i).and_then(Value::as_str))
                    != [
                        location.card,
                        spelled(locator.region),
                        location.number,
                        location.state,
                    ]
                    .map(Some)
            {
                return Err(format!("{key}: printing {int} is not what its file states"));
            }
            printings.insert(
                int,
                Printing {
                    card: location.card.to_owned(),
                    number: (location.state != "none").then(|| location.number.to_owned()),
                    available,
                },
            );
        }
    }
    if let Some(int) = locations.keys().next() {
        return Err(format!(
            "{key}: printing {int} has no regional bootstrap row"
        ));
    }
    Ok(printings)
}

impl Export {
    /// Read the region of `identity` from the export root holding the snapshot it names.
    ///
    /// # Errors
    /// A file is missing, is not the content the manifest or the identity names, or is not
    /// in a format this build reads.
    pub fn read(root: &Path, identity: &Identity) -> Result<Self, String> {
        let (snapshot, region) = (&identity.snapshot.sha256, spelled(identity.region));
        let manifest_path = format!("snapshots/manifests/{snapshot}.json");
        let manifest_text = read(&root.join(&manifest_path))?;
        if sha256(&manifest_text) != *snapshot {
            return Err(format!("{manifest_path}: not the snapshot of the inputs"));
        }
        let manifest: Manifest = parse(&manifest_text, &manifest_path)?;
        if !MANIFEST_FORMATS.contains(&manifest.format_version.as_str()) {
            return Err(format!("{manifest_path}: unknown snapshot format"));
        }
        let key = format!("card-location/{region}");
        let located = manifest
            .files
            .iter()
            .find(|file| file.key == key)
            .ok_or_else(|| format!("{manifest_path}: no {key}"))?;
        if located.purpose != "card-location" || located.region != Some(identity.region) {
            return Err(format!(
                "{key}: the manifest descriptor names another purpose or region"
            ));
        }
        let locator: Locator = parse(&named(root, located)?, &key)?;
        if locator.format_version != TEXT_FORMAT {
            return Err(format!("{key}: unknown snapshot format"));
        }
        let index_path = format!("construction/{snapshot}/{region}.json");
        let index: Index = parse(&read(&root.join(&index_path))?, &index_path)?;
        if index.construction_index_format != 1 {
            return Err(format!("{index_path}: unknown construction index format"));
        }
        let bound = index.snapshot.manifest_sha256 == format!("sha256:{snapshot}")
            && index.snapshot.data_version == manifest.data_version;
        if !bound || index.region != region || locator.region != identity.region {
            return Err(format!(
                "{index_path}: not of the inputs' snapshot and region"
            ));
        }
        let Columns { id, name, class } = index.cards;
        if id.len() != name.len() || id.len() != class.len() {
            return Err(format!("{index_path}: card columns differ in length"));
        }
        let cards = id
            .into_iter()
            .zip(name)
            .zip(class)
            .map(|((card, name), class)| {
                let class = usize::try_from(class)
                    .ok()
                    .and_then(|position| index.classes.get(position).cloned());
                (card, Card { name, class })
            })
            .collect();
        Ok(Self {
            region: identity.region,
            printings: printings(root, &manifest, &locator, &key)?,
            cards,
            formats: index.formats,
        })
    }

    /// The region read.
    #[must_use]
    pub const fn region(&self) -> Region {
        self.region
    }

    /// The printing a permanent `int_id` names in this region.
    #[must_use]
    pub fn printing(&self, int: u64) -> Option<&Printing> {
        self.printings.get(&int)
    }

    /// The construction name of a card the construction index holds.
    #[must_use]
    pub fn name(&self, card: &str) -> Option<u64> {
        self.cards.get(card).map(|facts| facts.name)
    }

    /// The restrictions of a format, when the export has them.
    #[must_use]
    pub fn rules(&self, format: &str) -> Option<&FormatRules> {
        self.formats.get(format)
    }

    /// Every way each class code is printed, as `printed` reads a card number's class.
    ///
    /// The export codes classes and the battle inputs print them; the cards both know join
    /// the two.
    pub(crate) fn class_prints<'text, F>(&self, printed: F) -> BTreeMap<String, BTreeSet<String>>
    where
        F: Fn(&str) -> Option<&'text str>,
    {
        let mut found = BTreeMap::<String, BTreeSet<String>>::new();
        for printing in self.printings.values() {
            let code = self
                .cards
                .get(&printing.card)
                .and_then(|card| card.class.as_deref());
            let class = printing.number.as_deref().and_then(&printed);
            if let (Some(code), Some(class)) = (code, class) {
                found
                    .entry(code.to_owned())
                    .or_default()
                    .insert(class.to_owned());
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::{Counted, FormatRules, Limit, Restriction, Scope};
    use alloc::collections::BTreeMap;
    use serde::Deserialize;
    use serde_json::{Value, json};

    /// The shared construction cases; this module is held to their restriction cases.
    const CASES: &str = include_str!("../../../docs/sim/deck-construction-cases.json");

    /// A member as the cases spell it: a construction name is its text there, a code here.
    #[derive(Deserialize)]
    struct Member {
        name: String,
        scope: Scope,
        #[serde(default)]
        option: u64,
    }

    #[derive(Deserialize)]
    struct Rule {
        id: String,
        kind: Limit,
        from: String,
        until: Option<String>,
        max: Option<u64>,
        max_groups: Option<u64>,
        members: Vec<Member>,
    }

    #[derive(Deserialize)]
    struct Range {
        from: String,
        until: Option<String>,
    }

    #[derive(Deserialize)]
    struct Standard {
        coverage: Vec<Range>,
        restrictions: Vec<Rule>,
    }

    /// Codes for construction names, in the order the names are first met.
    #[derive(Default)]
    struct Names(BTreeMap<String, u64>);

    impl Names {
        fn code(&mut self, name: &str) -> u64 {
            let next = u64::try_from(self.0.len()).unwrap();
            *self.0.entry(name.to_owned()).or_insert(next)
        }
    }

    fn coded(standard: Standard, names: &mut Names) -> FormatRules {
        let restrictions = standard
            .restrictions
            .into_iter()
            .map(|rule| Restriction {
                members: rule
                    .members
                    .iter()
                    .map(|member| (names.code(&member.name), member.scope, member.option))
                    .collect(),
                id: rule.id,
                kind: rule.kind,
                from: rule.from,
                until: rule.until,
                max: rule.max,
                max_groups: rule.max_groups,
            })
            .collect();
        FormatRules {
            coverage: standard
                .coverage
                .into_iter()
                .map(|range| (range.from, range.until))
                .collect(),
            restrictions,
        }
    }

    /// The filler cards of a case are in no restriction, so they are not counted.
    #[test]
    fn the_shared_restriction_cases_hold() {
        let cases: Value = serde_json::from_str(CASES).unwrap();
        let mut names = Names::default();
        let standard =
            serde_json::from_value(cases["index"]["formats"]["standard"].clone()).unwrap();
        let rules = coded(standard, &mut names);
        let mut checked = 0_usize;
        for case in cases["cases"].as_array().unwrap() {
            if case["rule"] != "restriction" {
                continue;
            }
            checked = checked.saturating_add(1);
            let mut entries = Vec::new();
            for (section, evolve) in [("main", false), ("evolve", true)] {
                for row in case["deck"][section].as_array().unwrap() {
                    let number = row[0].as_str().unwrap();
                    let name = cases["index"]["cards"][number]["name"].as_str().unwrap();
                    entries.push(Counted {
                        name: names.code(name),
                        evolve,
                        count: row[1].as_u64().unwrap(),
                        number,
                    });
                }
            }
            let date = case["context"]["date"].as_str().unwrap();
            let found: Vec<Value> = rules
                .violations(date, &entries)
                .into_iter()
                .map(|broken| {
                    json!([
                        broken.code,
                        broken.numbers,
                        broken.count,
                        broken.max,
                        broken.from
                    ])
                })
                .collect();
            let expected: Vec<Value> = case["expect"]["violations"]
                .as_array()
                .unwrap()
                .iter()
                .map(|broken| {
                    let values = &broken["values"];
                    json!([
                        broken["code"],
                        broken["cards"],
                        values["count"],
                        values["max"],
                        values["from"]
                    ])
                })
                .collect();
            assert_eq!(found, expected, "{}", case["id"]);
            let unknown = case["expect"]["notes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|note| note["code"] == "restrictionsUnknown");
            assert_eq!(!rules.covers(date), unknown, "{}", case["id"]);
        }
        assert_ne!(checked, 0);
    }
}
