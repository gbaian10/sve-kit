use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use core::fmt;
use serde::{Deserialize, Deserializer, Serialize, Serializer, ser::SerializeMap as _};
use serde_json::{Value, json};

use super::object_table::{ObjectSlot, ObjectTable};
use super::{Player, int};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(super) enum Seat {
    P1,
    P2,
}

impl Seat {
    pub(super) const ALL: [Self; 2] = [Self::P1, Self::P2];

    pub(super) fn parse(name: &str) -> Option<Self> {
        match name {
            "P1" => Some(Self::P1),
            "P2" => Some(Self::P2),
            _ => None,
        }
    }

    pub(super) const fn opponent(self) -> Self {
        match self {
            Self::P1 => Self::P2,
            Self::P2 => Self::P1,
        }
    }

    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::P1 => "P1",
            Self::P2 => "P2",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Players {
    #[serde(rename = "P1")]
    p1: Arc<Player>,
    #[serde(rename = "P2")]
    p2: Arc<Player>,
}

impl Players {
    pub(super) fn new([p1, p2]: [Player; 2]) -> Self {
        Self {
            p1: Arc::new(p1),
            p2: Arc::new(p2),
        }
    }

    pub(super) fn get(&self, seat: Seat) -> &Player {
        match seat {
            Seat::P1 => &self.p1,
            Seat::P2 => &self.p2,
        }
    }

    pub(super) fn get_mut(&mut self, seat: Seat) -> &mut Player {
        Arc::make_mut(match seat {
            Seat::P1 => &mut self.p1,
            Seat::P2 => &mut self.p2,
        })
    }
}

macro_rules! zones {
    ($($variant:ident => $name:literal),+ $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
        pub(super) enum Zone {
            $(#[serde(rename = $name)] $variant),+
        }

        impl Zone {
            // This order is part of the pre-existing save and observation formats.
            pub(super) const ALL: [Self; 15] = [$(Self::$variant),+];

            pub(super) fn parse(name: &str) -> Option<Self> {
                match name {
                    $($name => Some(Self::$variant),)+
                    _ => None,
                }
            }

            pub(super) const fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name),+
                }
            }
        }
    }
}

zones! {
    Banish => "banish",
    Cemetery => "cemetery",
    Deck => "deck",
    Drive => "drive",
    Equipment => "equipment",
    Evolution => "evolution",
    EvolveDeck => "evolve_deck",
    Ex => "ex",
    Field => "field",
    Hand => "hand",
    LimitBreak => "limit_break",
    Race => "race",
    Resolution => "resolution",
    Trigger => "trigger",
    Void => "void",
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub(super) enum Member {
    Object(ZoneObject),
    Filler { filler: u64 },
    // Retain old fixture/save values with missing, nonstandard or annotated counts.
    Legacy(Value),
}

/// A zone's physical object. It shares its identifier with the table entry it was placed
/// from, so finding that entry again is a pointer comparison instead of a hash lookup.
#[derive(Clone)]
pub(super) struct ZoneObject {
    id: Arc<str>,
    slot: Option<ObjectSlot>,
}

impl ZoneObject {
    fn slot_in(&self, objects: &ObjectTable) -> Option<ObjectSlot> {
        self.slot
            .filter(|&slot| {
                objects
                    .key_at(slot)
                    .is_some_and(|key| Arc::ptr_eq(key, &self.id))
            })
            .or_else(|| objects.slot(&self.id))
    }
}

impl PartialEq for ZoneObject {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for ZoneObject {}

// Zone dumps print the identifier alone, as they did before slots were kept.
impl fmt::Debug for ZoneObject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&*self.id, f)
    }
}

impl Serialize for ZoneObject {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.id)
    }
}

impl Member {
    /// The zone entry for an object of `objects`, sharing that table's identifier.
    pub(super) fn placed(objects: &ObjectTable, id: &str) -> Self {
        let slot = objects.slot(id);
        let id = slot
            .and_then(|slot| objects.key_at(slot))
            .map_or_else(|| Arc::from(id), Arc::clone);
        Self::Object(ZoneObject { id, slot })
    }

    pub(super) fn from_legacy(value: Value) -> Self {
        if let Value::String(id) = value {
            return Self::Object(ZoneObject {
                id: Arc::from(id),
                slot: None,
            });
        }
        if let Some(fields) = value.as_object()
            && fields.len() == 1
            && let Some(filler) = fields.get("filler").and_then(Value::as_u64)
        {
            return Self::Filler { filler };
        }
        Self::Legacy(value)
    }

    pub(super) fn id(&self) -> Option<&str> {
        match self {
            Self::Object(object) => Some(&object.id),
            Self::Filler { .. } | Self::Legacy(_) => None,
        }
    }

    /// The object's slot in `objects`: `None` for anonymous entries, an error for an
    /// identifier the table does not hold.
    pub(super) fn slot(&self, objects: &ObjectTable) -> Option<crate::Result<ObjectSlot>> {
        let Self::Object(object) = self else {
            return None;
        };
        Some(
            object
                .slot_in(objects)
                .ok_or_else(|| crate::invalid(format!("unknown object: {}", object.id))),
        )
    }

    pub(super) fn observed_width(&self) -> Option<u64> {
        match self {
            Self::Object(_) => Some(1),
            Self::Filler { filler } => Some(*filler),
            Self::Legacy(value) => value.get("filler").and_then(Value::as_u64),
        }
    }

    pub(super) fn placement_width(&self) -> u64 {
        match self {
            Self::Legacy(value) if value.get("filler").is_none() => 1,
            Self::Object(_) | Self::Filler { .. } | Self::Legacy(_) => {
                self.observed_width().unwrap_or_default()
            }
        }
    }

    pub(super) fn anonymous_count(&self) -> i64 {
        match self {
            Self::Object(_) => 0,
            Self::Filler { filler } => i64::try_from(*filler).unwrap_or_default(),
            Self::Legacy(value) => value.get("filler").map_or(0, int),
        }
    }

    pub(super) fn count(&self) -> i64 {
        match self {
            Self::Object(_) => 1,
            Self::Legacy(value) if value.get("filler").is_none() => 1,
            Self::Filler { .. } | Self::Legacy(_) => self.anonymous_count(),
        }
    }
}

#[derive(Debug, Clone, Default)]
#[expect(clippy::rc_buffer, reason = "Zones change size when cards move.")]
pub(super) struct Zones([Option<Arc<Vec<Member>>>; Zone::ALL.len()]);

#[expect(
    clippy::indexing_slicing,
    clippy::as_conversions,
    reason = "Zone discriminants index the fixed array for all zones."
)]
impl Zones {
    pub(super) fn get(&self, zone: Zone) -> Option<&[Member]> {
        self.0[zone as usize].as_deref().map(Vec::as_slice)
    }

    pub(super) fn get_mut(&mut self, zone: Zone) -> Option<&mut Vec<Member>> {
        self.0[zone as usize].as_mut().map(Arc::make_mut)
    }

    pub(super) fn insert(&mut self, zone: Zone, items: Vec<Member>) {
        self.0[zone as usize] = Some(Arc::new(items));
    }

    pub(super) fn ensure(&mut self, zone: Zone) -> &mut Vec<Member> {
        Arc::make_mut(self.0[zone as usize].get_or_insert_with(Arc::default))
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (Zone, &[Member])> {
        Zone::ALL
            .into_iter()
            .filter_map(|zone| self.get(zone).map(|members| (zone, members)))
    }

    pub(super) fn values_mut(&mut self) -> impl Iterator<Item = &mut Vec<Member>> {
        self.0.iter_mut().flatten().map(Arc::make_mut)
    }
}

impl Serialize for Zones {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut map = serializer.serialize_map(Some(self.0.iter().flatten().count()))?;
        for (zone, members) in self.iter() {
            map.serialize_entry(zone.name(), members)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for Zones {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let mut zones = Self::default();
        for (zone, values) in BTreeMap::<Zone, Vec<Value>>::deserialize(deserializer)? {
            zones.insert(zone, values.into_iter().map(Member::from_legacy).collect());
        }
        Ok(zones)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PpPoints {
    current: i64,
    max: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
enum PpValue {
    Points(PpPoints),
    Legacy(Value),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct Pp(PpValue);

impl Pp {
    pub(super) const fn new(current: i64, max: i64) -> Self {
        Self(PpValue::Points(PpPoints { current, max }))
    }

    pub(super) fn from_legacy(value: Value) -> Self {
        if let Some(fields) = value.as_object()
            && fields.len() == 2
            && let Some(current) = fields.get("current").and_then(Value::as_i64)
            && let Some(max) = fields.get("max").and_then(Value::as_i64)
        {
            Self::new(current, max)
        } else {
            Self(PpValue::Legacy(value))
        }
    }

    pub(super) fn current(&self) -> Option<i64> {
        match &self.0 {
            PpValue::Points(points) => Some(points.current),
            PpValue::Legacy(value) => value.get("current").and_then(Value::as_i64),
        }
    }

    pub(super) fn maximum(&self) -> Option<i64> {
        match &self.0 {
            PpValue::Points(points) => Some(points.max),
            PpValue::Legacy(value) => value.get("max").and_then(Value::as_i64),
        }
    }

    pub(super) fn set_current(&mut self, amount: i64) {
        match &mut self.0 {
            PpValue::Points(points) => points.current = amount,
            PpValue::Legacy(value) => value["current"] = json!(amount),
        }
    }

    pub(super) fn set_maximum(&mut self, amount: i64) {
        match &mut self.0 {
            PpValue::Points(points) => points.max = amount,
            PpValue::Legacy(value) => value["max"] = json!(amount),
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct Leader {
    life: Option<i64>,
    attributes: Value,
}

impl Leader {
    pub(super) fn from_legacy(mut attributes: Value) -> Self {
        let life = attributes.get("life").and_then(Value::as_i64);
        if life.is_some()
            && let Some(fields) = attributes.as_object_mut()
        {
            fields.remove("life");
        }
        Self { life, attributes }
    }

    pub(super) const fn life(&self) -> Option<i64> {
        self.life
    }

    pub(super) fn class(&self) -> Option<&str> {
        self.attributes.get("class").and_then(Value::as_str)
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "A legacy leader with a malformed life value is overwritten as before."
    )]
    pub(super) fn set_life(&mut self, life: i64) {
        if !self.attributes.is_object() {
            self.attributes["life"] = json!(life);
        }
        if let Some(fields) = self.attributes.as_object_mut() {
            fields.remove("life");
        }
        self.life = Some(life);
    }
}

impl Serialize for Leader {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let Some(life) = self.life else {
            return self.attributes.serialize(serializer);
        };
        let mut attributes = self.attributes.clone();
        if let Some(fields) = attributes.as_object_mut() {
            fields.insert("life".into(), json!(life));
        }
        attributes.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Leader {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        Ok(Self::from_legacy(Value::deserialize(deserializer)?))
    }
}
