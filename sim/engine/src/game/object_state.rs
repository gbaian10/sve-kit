use crate::{Result, invalid};
use alloc::collections::BTreeMap;
use core::{mem, result};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Number, Value};

const FACE: &str = "face";
const EVOLVED_WITH: &str = "evolved_with";

#[derive(Debug, Clone, PartialEq)]
enum LegacyField<T> {
    Missing,
    Null,
    Typed(T),
    Other(Box<Value>),
}

impl<T> LegacyField<T> {
    fn import(value: Option<Value>, parse: impl FnOnce(Value) -> result::Result<T, Value>) -> Self {
        match value {
            None => Self::Missing,
            Some(Value::Null) => Self::Null,
            Some(value) => match parse(value) {
                Ok(value) => Self::Typed(value),
                Err(value) => Self::Other(Box::new(value)),
            },
        }
    }

    fn export(&self, format: impl FnOnce(&T) -> Value) -> Option<Value> {
        match self {
            Self::Missing => None,
            Self::Null => Some(Value::Null),
            Self::Typed(value) => Some(format(value)),
            Self::Other(value) => Some(value.as_ref().clone()),
        }
    }

    const fn is_null_or_missing(&self) -> bool {
        matches!(self, Self::Null | Self::Missing)
    }
}

impl<T> LegacyField<BTreeMap<String, T>> {
    #[expect(
        clippy::panic,
        reason = "Legacy JSON indexing rejected writes to non-map values by panicking."
    )]
    fn map_for_write(&mut self) -> &mut BTreeMap<String, T> {
        if self.is_null_or_missing() {
            *self = Self::Typed(BTreeMap::new());
        }
        match self {
            Self::Typed(map) => map,
            Self::Missing | Self::Null | Self::Other(_) => {
                panic!("object state field is not a map")
            }
        }
    }
}

macro_rules! fields {
    ($name:ident { $($variant:ident => $key:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug)]
        pub(in crate::game) enum $name {
            $($variant),+
        }

        impl $name {
            const ALL: &'static [Self] = &[$(Self::$variant),+];

            #[expect(clippy::as_conversions, reason = "Field discriminants are consecutive array indices.")]
            const fn index(self) -> usize {
                self as usize
            }

            pub(super) const fn key(self) -> &'static str {
                match self {
                    $(Self::$variant => $key),+
                }
            }
        }
    };
}

fields!(Flag {
    Acted => "acted",
    BaneDamaged => "bane_damaged",
    ControlChangedThisTurn => "control_changed_this_turn",
    CreationPrintSelected => "creation_print_selected",
    DamagedThisTurn => "damaged_this_turn",
    EnteredThisTurn => "entered_this_turn",
    Evolved => "evolved",
    EvolvedAfterControlChange => "evolved_after_control_change",
    FaceUp => "face_up",
    FinalLimitBroken => "final_limit_broken",
    LimitBroken => "limit_broken",
    PregameHidden => "pregame_hidden",
    Racing => "racing",
    RideUsed => "ride_used",
    Silenced => "silenced",
    StatsIncreasedThisTurn => "stats_increased_this_turn",
    SuperEvolved => "super_evolved",
});

fields!(ObjectNumber {
    AttacksThisTurn => "attacks_this_turn",
    Cost => "cost",
    Damage => "damage",
    Hp => "hp",
    MaxHp => "max_hp",
    Power => "power",
});

fields!(ObjectText {
    CardType => "card_type",
    EnteredBy => "entered_by",
    EnteredFrom => "entered_from",
    EquippedTo => "equipped_to",
    LimitBreakOf => "limit_break_of",
});

#[derive(Clone, Debug, PartialEq)]
pub(in crate::game) enum CounterAmount {
    Number(Number),
    Fixture(Value),
}

impl CounterAmount {
    fn import(value: Value) -> Self {
        if let Value::Number(number) = value {
            Self::Number(number)
        } else {
            Self::Fixture(value)
        }
    }

    fn export(&self) -> Value {
        match self {
            Self::Number(number) => Value::Number(number.clone()),
            Self::Fixture(value) => value.clone(),
        }
    }

    pub(in crate::game) fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Number(number) => number.as_i64(),
            Self::Fixture(_) => None,
        }
    }

    pub(in crate::game) fn as_u64(&self) -> Option<u64> {
        match self {
            Self::Number(number) => number.as_u64(),
            Self::Fixture(_) => None,
        }
    }
}

#[derive(Clone, Debug)]
pub(in crate::game) enum ResourceLinks {
    Ids(Vec<String>),
    Fixture(Value),
}

impl ResourceLinks {
    fn import(mut value: Value) -> Self {
        if let Some(values) = value.as_array_mut()
            && values.iter().all(Value::is_string)
        {
            return Self::Ids(
                mem::take(values)
                    .into_iter()
                    .filter_map(|member| into_string(member).ok())
                    .collect(),
            );
        }
        Self::Fixture(value)
    }

    fn export(&self) -> Value {
        match self {
            Self::Ids(ids) => Value::from(ids.clone()),
            Self::Fixture(value) => value.clone(),
        }
    }

    pub(in crate::game) fn members(&self) -> Option<impl Iterator<Item = Option<&str>>> {
        let (ids, values) = match self {
            Self::Ids(ids) => (ids.as_slice(), &[][..]),
            Self::Fixture(value) => (&[][..], value.as_array()?.as_slice()),
        };
        Some(
            ids.iter()
                .map(|id| Some(id.as_str()))
                .chain(values.iter().map(Value::as_str)),
        )
    }
}

fn into_string(value: Value) -> result::Result<String, Value> {
    if let Value::String(text) = value {
        Ok(text)
    } else {
        Err(value)
    }
}

fn import_map<T>(
    value: Value,
    parse: impl Fn(Value) -> T,
) -> result::Result<BTreeMap<String, T>, Value> {
    if let Value::Object(entries) = value {
        Ok(entries
            .into_iter()
            .map(|(key, entry)| (key, parse(entry)))
            .collect())
    } else {
        Err(value)
    }
}

fn export_map<T>(entries: &BTreeMap<String, T>, format: impl Fn(&T) -> Value) -> Value {
    Value::Object(
        entries
            .iter()
            .map(|(key, value)| (key.clone(), format(value)))
            .collect(),
    )
}

type Counters = BTreeMap<String, CounterAmount>;
type Links = BTreeMap<String, ResourceLinks>;

#[derive(Debug, Clone)]
pub(super) struct ObjectState {
    face: LegacyField<u64>,
    evolved_with: LegacyField<String>,
    flags: [Option<bool>; Flag::ALL.len()],
    numbers: [Option<i64>; ObjectNumber::ALL.len()],
    texts: [Option<String>; ObjectText::ALL.len()],
    counters: LegacyField<Counters>,
    links: LegacyField<Links>,
    keywords: LegacyField<Vec<Value>>,
    // Preserve unknown keys and malformed fixture values without allocating for ordinary objects.
    attributes: Value,
}

#[expect(
    clippy::indexing_slicing,
    reason = "Field enums only index their corresponding fixed arrays."
)]
impl ObjectState {
    pub(super) fn new(face: usize, power: i64, hp: i64) -> Result<Self> {
        let mut state = Self {
            face: LegacyField::Missing,
            evolved_with: LegacyField::Missing,
            flags: [None; Flag::ALL.len()],
            numbers: [None; ObjectNumber::ALL.len()],
            texts: Default::default(),
            counters: LegacyField::Typed(BTreeMap::new()),
            links: LegacyField::Missing,
            keywords: LegacyField::Typed(Vec::new()),
            attributes: Value::Object(Map::new()),
        };
        state.set_face(face)?;
        state.numbers[ObjectNumber::Power.index()] = Some(power);
        state.numbers[ObjectNumber::Hp.index()] = Some(hp);
        state.numbers[ObjectNumber::MaxHp.index()] = Some(hp);
        state.numbers[ObjectNumber::Damage.index()] = Some(0);
        for flag in [
            Flag::Acted,
            Flag::Evolved,
            Flag::EnteredThisTurn,
            Flag::Silenced,
            Flag::StatsIncreasedThisTurn,
        ] {
            state.flags[flag.index()] = Some(false);
        }
        Ok(state)
    }

    pub(super) fn from_legacy(mut attributes: Value) -> Self {
        let mut take = |key| {
            let attrs = attributes.as_object_mut()?;
            attrs.remove(key)
        };
        let mut state = Self {
            face: LegacyField::import(take(FACE), |value| value.as_u64().ok_or(value)),
            evolved_with: LegacyField::import(take(EVOLVED_WITH), into_string),
            flags: [None; Flag::ALL.len()],
            numbers: [None; ObjectNumber::ALL.len()],
            texts: Default::default(),
            counters: LegacyField::import(take("counters"), |value| {
                import_map(value, CounterAmount::import)
            }),
            links: LegacyField::import(take("links"), |value| {
                import_map(value, ResourceLinks::import)
            }),
            keywords: LegacyField::import(take("keywords"), |value| {
                if let Value::Array(keywords) = value {
                    Ok(keywords)
                } else {
                    Err(value)
                }
            }),
            attributes,
        };
        if let Some(attrs) = state.attributes.as_object_mut() {
            for &flag in Flag::ALL {
                if let Some(value) = attrs.get(flag.key()).and_then(Value::as_bool) {
                    state.flags[flag.index()] = Some(value);
                    attrs.remove(flag.key());
                }
            }
            for &number in ObjectNumber::ALL {
                if let Some(value) = attrs.get(number.key()).and_then(Value::as_i64) {
                    state.numbers[number.index()] = Some(value);
                    attrs.remove(number.key());
                }
            }
            for &text in ObjectText::ALL {
                if attrs.get(text.key()).is_some_and(Value::is_string)
                    && let Some(Value::String(value)) = attrs.remove(text.key())
                {
                    state.texts[text.index()] = Some(value);
                }
            }
            if attrs.is_empty() {
                *attrs = Map::new();
            }
        }
        state
    }

    pub(super) fn to_legacy(&self) -> Value {
        let mut attrs = self.attributes.clone();
        for (key, value) in [
            (FACE, self.face.export(|ordinal| Value::from(*ordinal))),
            (
                EVOLVED_WITH,
                self.evolved_with.export(|link| Value::from(link.clone())),
            ),
            (
                "counters",
                self.counters
                    .export(|entries| export_map(entries, CounterAmount::export)),
            ),
            (
                "links",
                self.links
                    .export(|entries| export_map(entries, ResourceLinks::export)),
            ),
            (
                "keywords",
                self.keywords.export(|keys| Value::Array(keys.clone())),
            ),
        ] {
            if let Some(value) = value {
                attrs[key] = value;
            }
        }
        for &flag in Flag::ALL {
            if let Some(value) = self.flag(flag) {
                attrs[flag.key()] = Value::Bool(value);
            }
        }
        for &number in ObjectNumber::ALL {
            if let Some(value) = self.number(number) {
                attrs[number.key()] = Value::from(value);
            }
        }
        for &text in ObjectText::ALL {
            if let Some(value) = self.text(text) {
                attrs[text.key()] = Value::from(value);
            }
        }
        attrs
    }

    pub(super) const fn face_ordinal(&self) -> Option<u64> {
        match self.face {
            LegacyField::Typed(face) => Some(face),
            LegacyField::Missing | LegacyField::Null | LegacyField::Other(_) => None,
        }
    }

    // Some legacy rule readers interpreted missing and non-integer faces as the front.
    pub(super) fn signed_face_or_front(&self) -> i64 {
        match &self.face {
            LegacyField::Typed(face) => i64::try_from(*face).unwrap_or_default(),
            LegacyField::Other(face) => face.as_i64().unwrap_or_default(),
            LegacyField::Missing | LegacyField::Null => 0,
        }
    }

    pub(super) const fn is_front(&self) -> bool {
        matches!(self.face, LegacyField::Typed(0))
    }

    pub(super) fn face_matches(&self, other: &Self) -> bool {
        self.face == other.face
            || (self.face.is_null_or_missing() && other.face.is_null_or_missing())
    }

    pub(super) fn legacy_face(&self) -> Value {
        self.face
            .export(|ordinal| Value::from(*ordinal))
            .unwrap_or(Value::Null)
    }

    pub(super) fn set_face(&mut self, face: usize) -> Result<()> {
        self.face = LegacyField::Typed(u64::try_from(face).map_err(invalid)?);
        Ok(())
    }

    pub(super) fn evolved_with(&self) -> Option<&str> {
        match &self.evolved_with {
            LegacyField::Typed(link) => Some(link),
            LegacyField::Missing | LegacyField::Null | LegacyField::Other(_) => None,
        }
    }

    pub(super) fn checked_evolution_link(&self) -> Result<Option<&str>> {
        if self.has_evolution_link_value() {
            self.evolved_with()
                .map(Some)
                .ok_or_else(|| invalid("invalid evolution link"))
        } else {
            Ok(None)
        }
    }

    pub(super) const fn has_evolution_link_value(&self) -> bool {
        !self.evolved_with.is_null_or_missing()
    }

    pub(super) fn set_evolved_with(&mut self, link: &str) {
        self.evolved_with = LegacyField::Typed(link.into());
    }

    pub(super) const fn flag(&self, flag: Flag) -> Option<bool> {
        self.flags[flag.index()]
    }

    pub(super) fn is(&self, flag: Flag) -> bool {
        self.flag(flag).unwrap_or_default()
    }

    pub(super) fn has_flag(&self, flag: Flag) -> bool {
        self.flag(flag).is_some() || self.attributes.get(flag.key()).is_some()
    }

    pub(super) fn set_flag(&mut self, flag: Flag, value: bool) {
        self.clear_legacy(flag.key());
        self.flags[flag.index()] = Some(value);
    }

    pub(super) fn clear_flag(&mut self, flag: Flag) {
        self.remove_legacy(flag.key());
        self.flags[flag.index()] = None;
    }

    pub(super) const fn number(&self, field: ObjectNumber) -> Option<i64> {
        self.numbers[field.index()]
    }

    pub(super) fn number_or_zero(&self, field: ObjectNumber) -> i64 {
        self.number(field).unwrap_or_default()
    }

    pub(super) fn has_number(&self, field: ObjectNumber) -> bool {
        self.number(field).is_some() || self.attributes.get(field.key()).is_some()
    }

    pub(super) fn set_number(&mut self, field: ObjectNumber, value: i64) {
        self.clear_legacy(field.key());
        self.numbers[field.index()] = Some(value);
    }

    pub(super) fn legacy_number(&self, field: ObjectNumber) -> Value {
        self.number(field)
            .map_or_else(|| self.attributes[field.key()].clone(), Value::from)
    }

    pub(super) fn set_legacy_number(&mut self, field: ObjectNumber, value: Value) {
        if let Some(number) = value.as_i64() {
            self.set_number(field, number);
        } else {
            self.numbers[field.index()] = None;
            self.attributes[field.key()] = value;
        }
    }

    pub(super) fn text(&self, field: ObjectText) -> Option<&str> {
        self.texts[field.index()].as_deref()
    }

    pub(super) fn checked_text(&self, field: ObjectText) -> Result<Option<&str>> {
        if self
            .attributes
            .get(field.key())
            .is_some_and(|value| !value.is_null())
        {
            return Err(invalid("invalid attachment link"));
        }
        Ok(self.text(field))
    }

    pub(super) fn set_text(&mut self, field: ObjectText, text: &str) {
        self.clear_legacy(field.key());
        self.texts[field.index()] = Some(text.into());
    }

    pub(super) fn copy_text_or_null(&mut self, from: &Self, field: ObjectText) {
        if let Some(value) = from.text(field) {
            self.set_text(field, value);
        } else {
            self.set_legacy_text(field, Some(from.attributes[field.key()].clone()));
        }
    }

    pub(super) fn clear_text_to_null(&mut self, field: ObjectText) {
        self.set_legacy_text(field, Some(Value::Null));
    }

    pub(super) fn legacy_text(&self, field: ObjectText) -> Option<Value> {
        self.text(field).map_or_else(
            || self.attributes.get(field.key()).cloned(),
            |value| Some(Value::from(value)),
        )
    }

    pub(super) fn set_legacy_text(&mut self, field: ObjectText, value: Option<Value>) {
        self.remove_legacy(field.key());
        self.texts[field.index()] = None;
        match value.map(into_string) {
            Some(Ok(text)) => {
                self.clear_legacy(field.key());
                self.texts[field.index()] = Some(text);
            }
            Some(Err(legacy)) => self.attributes[field.key()] = legacy,
            None => {}
        }
    }

    pub(super) const fn counters(&self) -> Option<&Counters> {
        match &self.counters {
            LegacyField::Typed(values) => Some(values),
            LegacyField::Missing | LegacyField::Null | LegacyField::Other(_) => None,
        }
    }

    pub(super) fn counter_or_zero(&self, key: &str) -> i64 {
        self.counters()
            .and_then(|values| values.get(key))
            .and_then(CounterAmount::as_i64)
            .unwrap_or_default()
    }

    pub(super) fn counters_match(&self, other: &Self) -> bool {
        self.counters == other.counters
            || (self.counters.is_null_or_missing() && other.counters.is_null_or_missing())
    }

    pub(super) fn set_counter(&mut self, key: &str, amount: impl Into<Number>) {
        self.clear_legacy("counters");
        let counters = self.counters.map_for_write();
        if let Some(value) = counters.get_mut(key) {
            *value = CounterAmount::Number(amount.into());
        } else {
            counters.insert(key.into(), CounterAmount::Number(amount.into()));
        }
    }

    pub(super) const fn has_links(&self) -> bool {
        !self.links.is_null_or_missing()
    }

    pub(super) const fn links(&self) -> Option<&Links> {
        match &self.links {
            LegacyField::Typed(links) => Some(links),
            LegacyField::Missing | LegacyField::Null | LegacyField::Other(_) => None,
        }
    }

    pub(super) fn resource_members(&self, kind: &str) -> impl Iterator<Item = Option<&str>> {
        self.links()
            .and_then(|links| links.get(kind))
            .and_then(ResourceLinks::members)
            .into_iter()
            .flatten()
    }

    pub(super) fn set_resource_links(&mut self, kind: &str, ids: Vec<String>) {
        self.clear_legacy("links");
        let links = self.links.map_for_write();
        links.insert(kind.into(), ResourceLinks::Ids(ids));
    }

    pub(super) fn fixture_keywords(&self) -> &[Value] {
        match &self.keywords {
            LegacyField::Typed(keys) => keys,
            LegacyField::Missing | LegacyField::Null | LegacyField::Other(_) => &[],
        }
    }

    pub(super) fn is_object(&self) -> bool {
        self.attributes.is_object()
    }

    fn remove_legacy(&mut self, key: &str) {
        if let Some(attrs) = self.attributes.as_object_mut() {
            attrs.remove(key);
        }
    }

    fn clear_legacy(&mut self, key: &str) {
        if self.attributes.is_null() {
            self.attributes = Value::Object(Map::new());
        }
        assert!(self.attributes.is_object(), "object state is not a map");
        self.remove_legacy(key);
    }
}

impl Serialize for ObjectState {
    fn serialize<S>(&self, serializer: S) -> result::Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        self.to_legacy().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ObjectState {
    fn deserialize<D>(deserializer: D) -> result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        Value::deserialize(deserializer).map(Self::from_legacy)
    }
}

#[cfg(test)]
mod tests {
    use super::ObjectState;
    use serde_json::{Value, json};

    #[test]
    #[expect(
        clippy::unwrap_used,
        reason = "A legacy null state must deserialize and accept a face write."
    )]
    fn a_face_write_materializes_a_legacy_null_state_on_export() {
        let mut state: ObjectState = serde_json::from_value(Value::Null).unwrap();
        state.set_face(1).unwrap();
        state.set_evolved_with("original");
        assert_eq!(
            serde_json::to_value(&state).unwrap(),
            json!({"face":1_u64, "evolved_with":"original"})
        );
    }
}
