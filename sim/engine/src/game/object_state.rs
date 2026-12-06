use crate::{Result, invalid};
use core::ops::{Index, IndexMut};
use core::result;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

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

/// Face and evolution link live outside the legacy attributes read by the remaining rules.
#[derive(Debug, Clone)]
pub(super) struct ObjectState {
    face: LegacyField<u64>,
    evolved_with: LegacyField<String>,
    attributes: Value,
}

impl ObjectState {
    pub(super) fn new(attributes: Value, face: usize) -> Result<Self> {
        let mut state = Self {
            face: LegacyField::Missing,
            evolved_with: LegacyField::Missing,
            attributes,
        };
        state.set_face(face)?;
        Ok(state)
    }

    pub(super) fn from_legacy(mut attributes: Value) -> Self {
        let (face, evolved_with) = attributes.as_object_mut().map_or((None, None), |attrs| {
            (attrs.remove(FACE), attrs.remove(EVOLVED_WITH))
        });
        Self {
            face: LegacyField::import(face, |value| value.as_u64().ok_or(value)),
            evolved_with: LegacyField::import(evolved_with, |value| {
                if let Value::String(link) = value {
                    Ok(link)
                } else {
                    Err(value)
                }
            }),
            attributes,
        }
    }

    pub(super) fn to_legacy(&self) -> Value {
        let mut attributes = self.attributes.clone();
        if let Some(face) = self.face.export(|ordinal| Value::from(*ordinal)) {
            attributes[FACE] = face;
        }
        if let Some(link) = self.evolved_with.export(|link| Value::from(link.clone())) {
            attributes[EVOLVED_WITH] = link;
        }
        attributes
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

    pub(super) fn get(&self, key: &str) -> Option<&Value> {
        debug_assert!(
            !matches!(key, FACE | EVOLVED_WITH),
            "use typed object state"
        );
        self.attributes.get(key)
    }

    pub(super) fn remove(&mut self, key: &str) {
        debug_assert!(
            !matches!(key, FACE | EVOLVED_WITH),
            "use typed object state"
        );
        if let Some(attributes) = self.attributes.as_object_mut() {
            attributes.remove(key);
        }
    }

    pub(super) fn is_object(&self) -> bool {
        self.attributes.is_object()
    }
}

impl Index<&str> for ObjectState {
    type Output = Value;

    fn index(&self, index: &str) -> &Value {
        self.get(index).unwrap_or(&Value::Null)
    }
}

impl IndexMut<&str> for ObjectState {
    fn index_mut(&mut self, index: &str) -> &mut Value {
        assert!(
            !matches!(index, FACE | EVOLVED_WITH),
            "use typed object state"
        );
        &mut self.attributes[index]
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
