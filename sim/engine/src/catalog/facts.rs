use crate::game::scalar;
use crate::{EngineFailure, Result, invalid};
use alloc::collections::BTreeSet;
use alloc::sync::Arc;
use serde_json::Value;

pub(crate) struct PrintedFaceFacts {
    pub(crate) kind: String,
    pub(crate) traits: Result<BTreeSet<String>>,
    /// `traits` in order, shared by observations of a card with no granted traits.
    pub(crate) trait_list: Arc<[String]>,
    pub(crate) cost: PrintedCost,
    /// Printed power and HP as a placed card starts with them.
    pub(crate) power: i64,
    pub(crate) hp: i64,
}

impl PrintedFaceFacts {
    pub(super) fn read(face: &Value) -> Self {
        let traits = read_traits(face);
        Self {
            trait_list: traits
                .as_ref()
                .map_or_else(|_| Arc::from([]), |traits| traits.iter().cloned().collect()),
            kind: face
                .get("card_type")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .into(),
            traits,
            cost: PrintedCost::read(face.get("cost").unwrap_or(&Value::Null)),
            power: scalar(&face["power"]),
            hp: scalar(&face["hp"]),
        }
    }
}

fn read_traits(face: &Value) -> Result<BTreeSet<String>> {
    let Some(traits) = face.get("traits") else {
        return Ok(BTreeSet::new());
    };
    traits
        .as_array()
        .ok_or_else(|| invalid("missing effective traits"))?
        .iter()
        .map(|item| {
            item.as_str()
                .map(str::to_owned)
                .ok_or_else(|| invalid("invalid effective trait"))
        })
        .collect()
}

pub(crate) enum PrintedCost {
    Absent,
    Amount(i64),
    Invalid(EngineFailure),
}

impl PrintedCost {
    pub(crate) fn read(value: &Value) -> Self {
        match value {
            Value::Null => Self::Absent,
            Value::String(text) if text == "-" => Self::Absent,
            Value::String(text) => text
                .parse()
                .map_or_else(|error| Self::Invalid(invalid(error)), Self::Amount),
            Value::Number(number) => number.as_i64().map_or_else(
                || Self::Invalid(invalid("invalid printed cost")),
                Self::Amount,
            ),
            Value::Bool(_) | Value::Array(_) | Value::Object(_) => {
                Self::Invalid(invalid("invalid printed cost"))
            }
        }
    }

    pub(crate) fn amount(&self) -> Result<i64> {
        match self {
            Self::Absent => Ok(0),
            Self::Amount(amount) => Ok(*amount),
            Self::Invalid(error) => Err(error.clone()),
        }
    }

    pub(crate) fn play_amount(&self) -> Result<i64> {
        match self {
            Self::Amount(amount) if *amount >= 0 => Ok(*amount),
            Self::Absent | Self::Amount(_) | Self::Invalid(_) => Err(EngineFailure::Unsupported(
                "internal D1 does not support missing printed card cost or nonnumeric/negative cost"
                    .into(),
            )),
        }
    }
}
