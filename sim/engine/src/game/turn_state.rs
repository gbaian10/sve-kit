use crate::game::EventCause;
use alloc::collections::{BTreeMap, VecDeque};
use alloc::sync::Arc;
use serde::de::Error as _;
use serde::ser::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use super::Seat;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum TurnPhase {
    Pregame,
    Start,
    Main,
    End,
}

// Strict deck admission probes a position whose turn is null; saves keep that shape.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct Turn(Option<TurnFields>);

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct TurnFields {
    #[serde(default, skip_serializing_if = "SavedField::is_omitted")]
    active: SavedField<Seat>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_value"
    )]
    elapsed_turns: Option<ElapsedTurns>,
    #[serde(default, skip_serializing_if = "SavedField::is_omitted")]
    first_player: SavedField<Seat>,
    #[serde(default, skip_serializing_if = "SavedField::is_omitted")]
    phase: SavedField<TurnPhase>,
    #[serde(flatten)]
    other: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct ElapsedTurns {
    #[serde(
        rename = "P1",
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_value"
    )]
    p1: Option<u64>,
    #[serde(
        rename = "P2",
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_value"
    )]
    p2: Option<u64>,
    #[serde(flatten)]
    other: BTreeMap<String, Value>,
}

impl Turn {
    pub(super) const fn is_null(&self) -> bool {
        self.0.is_none()
    }

    // Writing into a null turn creates the object, as indexing a null JSON value did.
    fn fields_mut(&mut self) -> &mut TurnFields {
        self.0.get_or_insert_with(TurnFields::default)
    }

    pub(super) fn active(&self) -> Option<Seat> {
        self.0.as_ref()?.active.value().copied()
    }

    pub(super) fn set_active(&mut self, seat: Seat) {
        self.fields_mut().active = SavedField::Value(seat);
    }

    pub(super) fn first_player(&self) -> Option<Seat> {
        self.0.as_ref()?.first_player.value().copied()
    }

    pub(super) fn choose_first(&mut self, seat: Seat) {
        self.fields_mut().first_player = SavedField::Value(seat);
        self.set_active(seat);
    }

    pub(super) fn phase(&self) -> Option<TurnPhase> {
        self.0.as_ref()?.phase.value().copied()
    }

    pub(super) fn set_phase(&mut self, phase: TurnPhase) {
        self.fields_mut().phase = SavedField::Value(phase);
    }

    pub(super) fn elapsed(&self, seat: Seat) -> Option<u64> {
        let turns = self.0.as_ref()?.elapsed_turns.as_ref()?;
        match seat {
            Seat::P1 => turns.p1,
            Seat::P2 => turns.p2,
        }
    }

    pub(super) fn signed_elapsed(&self, seat: &str) -> i64 {
        Seat::parse(seat)
            .and_then(|seat| self.elapsed(seat))
            .and_then(|count| i64::try_from(count).ok())
            .unwrap_or_default()
    }

    pub(super) fn set_elapsed(&mut self, seat: Seat, count: u64) {
        let turns = self
            .fields_mut()
            .elapsed_turns
            .get_or_insert_with(ElapsedTurns::default);
        match seat {
            Seat::P1 => turns.p1 = Some(count),
            Seat::P2 => turns.p2 = Some(count),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub(super) enum Flow {
    Main {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stage: Option<StartCheck>,
    },
    Pregame(OpeningFlow),
    Battle(Arc<Battle>),
    End {
        stage: EndStage,
    },
}

impl Flow {
    pub(super) const MAIN: Self = Self::Main { stage: None };

    pub(super) const fn opening(&self) -> Option<&OpeningFlow> {
        match self {
            Self::Pregame(opening) => Some(opening),
            Self::Main { .. } | Self::Battle(_) | Self::End { .. } => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum StartCheck {
    StartCheck,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum EndStage {
    Triggers,
    Guard,
    Quick,
    Discard,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct OpeningFlow {
    #[serde(flatten)]
    pub(super) stage: OpeningStage,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_value"
    )]
    pub(super) queue: Option<VecDeque<Seat>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_value"
    )]
    pub(super) selections: Option<BTreeMap<Seat, String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "stage", rename_all = "kebab-case")]
pub(super) enum OpeningStage {
    Amulet,
    First,
    Mulligan { mulligan_by: Seat },
}

// Older saves may lack battle members; readers reject them where the JSON reads failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Battle {
    #[serde(default, skip_serializing_if = "SavedField::is_omitted")]
    pub(super) attacker: SavedField<String>,
    #[serde(default, skip_serializing_if = "SavedField::is_omitted")]
    pub(super) attacker_generation: SavedField<u64>,
    #[serde(default, skip_serializing_if = "SavedField::is_omitted")]
    pub(super) cause: SavedField<EventCause>,
    #[serde(default, skip_serializing_if = "SavedField::is_omitted")]
    pub(super) decision: SavedField<Value>,
    #[serde(default, skip_serializing_if = "SavedField::is_omitted")]
    pub(super) target: SavedField<String>,
    #[serde(default, skip_serializing_if = "SavedField::is_omitted")]
    pub(super) target_generation: SavedField<u64>,
    #[serde(flatten)]
    pub(super) other: BTreeMap<String, Value>,
}

impl Battle {
    pub(super) fn attacker(&self) -> &str {
        self.attacker.value().map_or("", String::as_str)
    }

    pub(super) fn target(&self) -> &str {
        self.target.value().map_or("", String::as_str)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub(super) enum EndingRule {
    #[serde(rename = "1.2.2")]
    SimultaneousDefeat,
    #[serde(rename = "1.2.3")]
    Concession,
    #[serde(rename = "1.2.4")]
    Effect,
    #[serde(rename = "11.2.1")]
    Life,
    #[serde(rename = "11.2.2")]
    DrawFailure,
}

impl EndingRule {
    pub(super) const fn number(self) -> &'static str {
        match self {
            Self::SimultaneousDefeat => "1.2.2",
            Self::Concession => "1.2.3",
            Self::Effect => "1.2.4",
            Self::Life => "11.2.1",
            Self::DrawFailure => "11.2.2",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct GameOutcome {
    pub(super) winner: Option<Seat>,
    pub(super) rule: EndingRule,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SavedOutcome {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    by: Option<EndingRule>,
    ended: bool,
    #[serde(default, skip_serializing_if = "SavedField::is_omitted")]
    winner: SavedField<Seat>,
}

impl From<Option<GameOutcome>> for SavedOutcome {
    fn from(outcome: Option<GameOutcome>) -> Self {
        Self {
            by: outcome.map(|outcome| outcome.rule),
            ended: outcome.is_some(),
            winner: match outcome {
                Some(GameOutcome {
                    winner: Some(winner),
                    ..
                }) => SavedField::Value(winner),
                Some(GameOutcome { winner: None, .. }) => SavedField::Null,
                None => SavedField::Omitted,
            },
        }
    }
}

#[expect(
    clippy::ref_option,
    clippy::trivially_copy_pass_by_ref,
    reason = "Serde passes serialized fields by reference."
)]
pub(super) fn serialize_outcome<S>(
    outcome: &Option<GameOutcome>,
    serializer: S,
) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    SavedOutcome::from(*outcome).serialize(serializer)
}

pub(super) fn deserialize_outcome<'de, D>(deserializer: D) -> Result<Option<GameOutcome>, D::Error>
where
    D: Deserializer<'de>,
{
    let saved = SavedOutcome::deserialize(deserializer)?;
    match (saved.ended, saved.by, saved.winner) {
        (false, None, SavedField::Omitted) => Ok(None),
        (true, Some(rule), winner) if !winner.is_omitted() => Ok(Some(GameOutcome {
            winner: winner.value().copied(),
            rule,
        })),
        _ => Err(D::Error::custom("invalid game outcome")),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Room {
    #[serde(default, skip_serializing_if = "SavedField::is_omitted")]
    open_decklists: SavedField<bool>,
    #[serde(flatten)]
    other: BTreeMap<String, Value>,
}

impl Room {
    pub(super) fn open_decklists(&self) -> bool {
        self.open_decklists.value().copied().unwrap_or_default()
    }
}

// Older packets distinguish omitted members from explicitly null members.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub(super) enum SavedField<T> {
    #[default]
    Omitted,
    Null,
    Value(T),
}

impl<T> SavedField<T> {
    pub(super) fn from_option(value: Option<T>) -> Self {
        value.map_or(Self::Null, Self::Value)
    }

    pub(super) const fn is_omitted(&self) -> bool {
        matches!(self, Self::Omitted)
    }

    pub(super) const fn value(&self) -> Option<&T> {
        match self {
            Self::Value(value) => Some(value),
            Self::Omitted | Self::Null => None,
        }
    }
}

impl<'de, T> Deserialize<'de> for SavedField<T>
where
    T: Deserialize<'de>,
{
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        Option::deserialize(deserializer).map(|field| field.map_or(Self::Null, Self::Value))
    }
}

fn present_value<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

// State saves emitted JSON objects with lexicographically ordered keys.
pub(super) fn serialize_sorted<T, S>(value: &T, serializer: S) -> Result<S::Ok, S::Error>
where
    T: Serialize,
    S: Serializer,
{
    serde_json::to_value(value)
        .map_err(S::Error::custom)?
        .serialize(serializer)
}
