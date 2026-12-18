use super::turn_state::SavedField;
use crate::{Result, invalid};
use alloc::collections::BTreeMap;
use core::result;
use serde::de::{DeserializeOwned, Error};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Number, Value};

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

type Counters = BTreeMap<String, Number>;
type Links = BTreeMap<String, Vec<String>>;

#[derive(Debug, Clone, Default)]
pub(super) struct ObjectState {
    face: SavedField<u64>,
    evolved_with: SavedField<String>,
    flags: [SavedField<bool>; Flag::ALL.len()],
    numbers: [SavedField<i64>; ObjectNumber::ALL.len()],
    texts: [SavedField<String>; ObjectText::ALL.len()],
    counters: SavedField<Counters>,
    links: SavedField<Links>,
    keywords: SavedField<Vec<Value>>,
}

impl ObjectState {
    // Setup annotations outside the known fields cannot become authoritative state.
    pub(super) fn from_setup(mut attrs: Value) -> Result<Self> {
        let fields = attrs
            .as_object_mut()
            .ok_or_else(|| invalid("invalid object state"))?;
        Self::take_fields(fields).map_err(invalid)
    }

    fn take_fields(attrs: &mut Map<String, Value>) -> serde_json::Result<Self> {
        fn take<T>(attrs: &mut Map<String, Value>, key: &str) -> serde_json::Result<SavedField<T>>
        where
            T: DeserializeOwned,
        {
            attrs
                .remove(key)
                .map_or_else(|| Ok(SavedField::Omitted), serde_json::from_value)
        }
        let mut state = Self {
            face: take(attrs, "face")?,
            evolved_with: take(attrs, "evolved_with")?,
            counters: take(attrs, "counters")?,
            links: take(attrs, "links")?,
            keywords: take(attrs, "keywords")?,
            ..Self::default()
        };
        for (field, slot) in Flag::ALL.iter().zip(&mut state.flags) {
            *slot = take(attrs, field.key())?;
        }
        for (field, slot) in ObjectNumber::ALL.iter().zip(&mut state.numbers) {
            *slot = take(attrs, field.key())?;
        }
        for (field, slot) in ObjectText::ALL.iter().zip(&mut state.texts) {
            *slot = take(attrs, field.key())?;
        }
        Ok(state)
    }
}

impl<'de> Deserialize<'de> for ObjectState {
    fn deserialize<D>(deserializer: D) -> result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let Value::Object(mut attrs) = Value::deserialize(deserializer)? else {
            return Err(Error::custom("invalid object state"));
        };
        let state = Self::take_fields(&mut attrs).map_err(D::Error::custom)?;
        if let Some(key) = attrs.keys().next() {
            return Err(Error::custom(format!("unknown object state field: {key}")));
        }
        Ok(state)
    }
}

impl Serialize for ObjectState {
    fn serialize<S>(&self, serializer: S) -> result::Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        self.packet().serialize(serializer)
    }
}

fn insert<T>(field: &mut SavedField<BTreeMap<String, T>>, key: &str, value: T) {
    if let SavedField::Value(map) = field {
        if let Some(entry) = map.get_mut(key) {
            *entry = value;
        } else {
            map.insert(key.into(), value);
        }
    } else {
        *field = SavedField::Value(BTreeMap::from([(key.into(), value)]));
    }
}

#[expect(
    clippy::indexing_slicing,
    reason = "Field enums only index their corresponding fixed arrays."
)]
impl ObjectState {
    pub(super) fn new(face: usize, power: i64, hp: i64) -> Result<Self> {
        let mut state = Self {
            counters: SavedField::Value(BTreeMap::new()),
            keywords: SavedField::Value(Vec::new()),
            ..Self::default()
        };
        state.set_face(face)?;
        state.set_number(ObjectNumber::Power, power);
        state.set_number(ObjectNumber::Hp, hp);
        state.set_number(ObjectNumber::MaxHp, hp);
        state.set_number(ObjectNumber::Damage, 0);
        for flag in [
            Flag::Acted,
            Flag::Evolved,
            Flag::EnteredThisTurn,
            Flag::Silenced,
            Flag::StatsIncreasedThisTurn,
        ] {
            state.set_flag(flag, false);
        }
        Ok(state)
    }

    pub(super) fn packet(&self) -> Value {
        fn put<T>(attrs: &mut Map<String, Value>, key: &str, field: &SavedField<T>)
        where
            T: Serialize,
        {
            if !field.is_omitted() {
                attrs.insert(key.into(), serde_json::json!(field));
            }
        }
        let mut attrs = Map::new();
        put(&mut attrs, "face", &self.face);
        put(&mut attrs, "evolved_with", &self.evolved_with);
        put(&mut attrs, "counters", &self.counters);
        put(&mut attrs, "links", &self.links);
        put(&mut attrs, "keywords", &self.keywords);
        for (field, value) in Flag::ALL.iter().zip(&self.flags) {
            put(&mut attrs, field.key(), value);
        }
        for (field, value) in ObjectNumber::ALL.iter().zip(&self.numbers) {
            put(&mut attrs, field.key(), value);
        }
        for (field, value) in ObjectText::ALL.iter().zip(&self.texts) {
            put(&mut attrs, field.key(), value);
        }
        Value::Object(attrs)
    }

    pub(super) const fn face_ordinal(&self) -> Option<u64> {
        self.face.value().copied()
    }

    pub(super) fn signed_face_or_front(&self) -> i64 {
        self.face_ordinal()
            .and_then(|face| i64::try_from(face).ok())
            .unwrap_or_default()
    }

    pub(super) const fn is_front(&self) -> bool {
        matches!(self.face, SavedField::Value(0))
    }

    pub(super) fn face_matches(&self, other: &Self) -> bool {
        self.face_ordinal() == other.face_ordinal()
    }

    pub(super) fn set_face(&mut self, face: usize) -> Result<()> {
        self.face = SavedField::Value(u64::try_from(face).map_err(invalid)?);
        Ok(())
    }

    pub(super) fn evolved_with(&self) -> Option<&str> {
        self.evolved_with.value().map(String::as_str)
    }

    pub(super) const fn has_evolution_link_value(&self) -> bool {
        self.evolved_with.value().is_some()
    }

    pub(super) fn set_evolved_with(&mut self, link: &str) {
        self.evolved_with = SavedField::Value(link.into());
    }

    pub(super) const fn flag(&self, flag: Flag) -> Option<bool> {
        self.flags[flag.index()].value().copied()
    }

    pub(super) fn is(&self, flag: Flag) -> bool {
        self.flag(flag).unwrap_or_default()
    }

    pub(super) const fn has_flag(&self, flag: Flag) -> bool {
        !self.flags[flag.index()].is_omitted()
    }

    pub(super) const fn set_flag(&mut self, flag: Flag, value: bool) {
        self.flags[flag.index()] = SavedField::Value(value);
    }

    pub(super) const fn clear_flag(&mut self, flag: Flag) {
        self.flags[flag.index()] = SavedField::Omitted;
    }

    pub(super) const fn number(&self, field: ObjectNumber) -> Option<i64> {
        self.numbers[field.index()].value().copied()
    }

    pub(super) fn number_or_zero(&self, field: ObjectNumber) -> i64 {
        self.number(field).unwrap_or_default()
    }

    pub(super) const fn has_number(&self, field: ObjectNumber) -> bool {
        !self.numbers[field.index()].is_omitted()
    }

    pub(super) const fn set_number(&mut self, field: ObjectNumber, value: i64) {
        self.numbers[field.index()] = SavedField::Value(value);
    }

    pub(super) fn restore_number(&mut self, field: ObjectNumber, value: Option<i64>) {
        self.numbers[field.index()] = SavedField::from_option(value);
    }

    pub(super) fn text(&self, field: ObjectText) -> Option<&str> {
        self.texts[field.index()].value().map(String::as_str)
    }

    pub(super) fn set_text(&mut self, field: ObjectText, text: &str) {
        self.texts[field.index()] = SavedField::Value(text.into());
    }

    pub(super) fn copy_text_or_null(&mut self, from: &Self, field: ObjectText) {
        self.texts[field.index()] = SavedField::from_option(from.text(field).map(str::to_owned));
    }

    pub(super) fn clear_text_to_null(&mut self, field: ObjectText) {
        self.texts[field.index()] = SavedField::Null;
    }

    pub(super) fn saved_text(&self, field: ObjectText) -> SavedField<String> {
        self.texts[field.index()].clone()
    }

    pub(super) fn restore_text(&mut self, field: ObjectText, value: SavedField<String>) {
        self.texts[field.index()] = value;
    }

    pub(super) const fn counters(&self) -> Option<&Counters> {
        self.counters.value()
    }

    pub(super) fn counter_or_zero(&self, key: &str) -> i64 {
        self.counters()
            .and_then(|values| values.get(key))
            .and_then(Number::as_i64)
            .unwrap_or_default()
    }

    pub(super) fn counters_match(&self, other: &Self) -> bool {
        self.counters() == other.counters()
    }

    pub(super) fn set_counter(&mut self, key: &str, amount: impl Into<Number>) {
        insert(&mut self.counters, key, amount.into());
    }

    pub(super) const fn has_links(&self) -> bool {
        self.links.value().is_some()
    }

    pub(super) const fn links(&self) -> Option<&Links> {
        self.links.value()
    }

    pub(super) fn resource_members(&self, kind: &str) -> impl Iterator<Item = &str> {
        self.links()
            .and_then(|links| links.get(kind))
            .into_iter()
            .flatten()
            .map(String::as_str)
    }

    pub(super) fn set_resource_links(&mut self, kind: &str, ids: Vec<String>) {
        insert(&mut self.links, kind, ids);
    }

    pub(super) fn fixture_keywords(&self) -> &[Value] {
        self.keywords.value().map_or(&[], Vec::as_slice)
    }
}
