//! The strategies a host seats by name, each with the limits a caller may only lower.
//!
//! A host passes a seed it has already derived for the seat; the roster never sees a match's
//! own seed, and deriving one stays with whoever schedules matches.

use super::fable_v2_1::{FableV21, TURN_CANDIDATES, Think};
use super::{BasicPolicy, Lookahead, RandomPolicy, Strategy, THINK_CANDIDATES, THINK_EDGES};
use crate::game::player::{Hypothesis, Viewer};
use serde::{Deserialize, Deserializer};

/// A strategy the roster can seat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Roster {
    /// The engine's basic policy.
    Basic,
    /// Random answers inside the domain each question states, drawn from the seed.
    Random,
    /// The one-step strategy, which supposes the cards its seat cannot see.
    Lookahead,
    /// The turn-planning strategy with the named search budget.
    FableV21(Think),
}

/// Limits a caller lowers below a kind's own. A field left out keeps the kind's limit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Budget {
    /// Decisions one think may apply.
    #[serde(default, deserialize_with = "present_limit")]
    pub edges: Option<u64>,
    /// Answers one think lists for a question.
    #[serde(default, deserialize_with = "present_limit")]
    pub candidates: Option<usize>,
}

fn present_limit<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

/// Why the roster seated nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RosterError {
    /// The budget is malformed, names a limit the kind does not have, or is not lower than
    /// the kind's own.
    #[error("budget not allowed for this strategy")]
    Budget,
}

impl Budget {
    /// A budget stated as a JSON object.
    ///
    /// # Errors
    /// The text is not such an object, or names a field no budget has.
    pub fn parse(text: &str) -> Result<Self, RosterError> {
        // Serde also accepts positional arrays for JSON structs by default.
        if !text.trim_ascii_start().starts_with('{') {
            return Err(RosterError::Budget);
        }
        serde_json::from_str(text).map_err(|_error| RosterError::Budget)
    }
}

impl Roster {
    /// The kind a host names on the wire.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "basic" => Some(Self::Basic),
            "random" => Some(Self::Random),
            "lookahead" => Some(Self::Lookahead),
            "fable-v2.1" => Some(Self::FableV21(Think::Standard)),
            "fable-v2.1@456" => Some(Self::FableV21(Think::Edges456)),
            _ => None,
        }
    }

    /// Whether a seat of this kind supposes hidden cards, and so plays as it is named only
    /// when it is given a hypothesis.
    #[must_use]
    pub const fn supposes(self) -> bool {
        matches!(self, Self::Lookahead | Self::FableV21(_))
    }

    /// A fresh instance for `viewer` at the kind's own limits. A kind that supposes nothing
    /// ignores `hypothesis`, and one that draws nothing ignores `seed`.
    #[must_use]
    pub fn seat(
        self,
        viewer: Viewer,
        hypothesis: Option<Hypothesis>,
        seed: u64,
    ) -> Box<dyn Strategy> {
        self.build(viewer, hypothesis, seed, None)
    }

    /// [`Self::seat`] within `budget`.
    ///
    /// # Errors
    /// The budget names a limit this kind does not have, or one that is zero or above the
    /// kind's own.
    pub fn seat_within(
        self,
        viewer: Viewer,
        hypothesis: Option<Hypothesis>,
        seed: u64,
        budget: &Budget,
    ) -> Result<Box<dyn Strategy>, RosterError> {
        let limits = self.limits(budget)?;
        Ok(self.build(viewer, hypothesis, seed, limits))
    }

    fn limits(self, budget: &Budget) -> Result<Option<(u64, usize)>, RosterError> {
        match self {
            Self::Basic | Self::Random if *budget == Budget::default() => Ok(None),
            Self::Basic | Self::Random => Err(RosterError::Budget),
            Self::Lookahead => Self::lowered(budget, THINK_EDGES, THINK_CANDIDATES),
            Self::FableV21(think) => Self::lowered(budget, think.edges(), TURN_CANDIDATES),
        }
    }

    fn lowered(
        budget: &Budget,
        max_edges: u64,
        max_candidates: usize,
    ) -> Result<Option<(u64, usize)>, RosterError> {
        let edges = budget.edges.unwrap_or(max_edges);
        let candidates = budget.candidates.unwrap_or(max_candidates);
        if (1..=max_edges).contains(&edges) && (1..=max_candidates).contains(&candidates) {
            Ok(Some((edges, candidates)))
        } else {
            Err(RosterError::Budget)
        }
    }

    fn build(
        self,
        viewer: Viewer,
        hypothesis: Option<Hypothesis>,
        seed: u64,
        limits: Option<(u64, usize)>,
    ) -> Box<dyn Strategy> {
        match self {
            Self::Basic => Box::new(BasicPolicy::new(viewer)),
            Self::Random => Box::new(RandomPolicy::new(seed, viewer)),
            Self::Lookahead => {
                let seat = Lookahead::new(viewer, hypothesis, seed);
                Box::new(match limits {
                    Some((edges, candidates)) => seat.limited(edges, candidates),
                    None => seat,
                })
            }
            Self::FableV21(think) => {
                let (edges, candidates) =
                    limits.unwrap_or_else(|| (think.edges(), TURN_CANDIDATES));
                Box::new(FableV21::new(viewer, hypothesis, seed, edges, candidates))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Budget, Roster, RosterError};
    use crate::game::player::Viewer;

    /// The viewer of the seat `kind` gets within `budget`.
    fn within(kind: &str, budget: &str) -> Result<Viewer, RosterError> {
        let roster = Roster::named(kind).ok_or(RosterError::Budget)?;
        let budget = Budget::parse(budget)?;
        let seat = roster.seat_within(Viewer::P2, None, 1, &budget)?;
        Ok(seat.viewer())
    }

    #[test]
    fn a_budget_may_only_lower_the_limits_its_kind_has() {
        assert_eq!(Roster::named("opus"), None);
        assert_eq!(Roster::named("Basic"), None);
        for (kind, budget) in [
            ("basic", "{}"),
            ("random", "{}"),
            ("lookahead", "{}"),
            ("lookahead", r#"{"edges":1000}"#),
            ("lookahead", r#"{"edges":5000,"candidates":64}"#),
            ("lookahead", r#"{"edges":1,"candidates":1}"#),
            ("fable-v2.1", r#"{"edges":228}"#),
            ("fable-v2.1@456", r#"{"edges":456,"candidates":64}"#),
        ] {
            assert_eq!(within(kind, budget), Ok(Viewer::P2), "{kind} {budget}");
        }
        for (kind, budget) in [
            ("basic", r#"{"edges":10}"#),
            ("basic", r#"{"edges":null}"#),
            ("random", r#"{"candidates":1}"#),
            ("random", r#"{"candidates":null}"#),
            ("lookahead", r#"{"edges":5001}"#),
            ("lookahead", r#"{"candidates":65}"#),
            ("lookahead", r#"{"edges":0}"#),
            ("lookahead", r#"{"candidates":0}"#),
            ("lookahead", r#"{"edges":null}"#),
            ("lookahead", r#"{"edges":-1}"#),
            ("lookahead", r#"{"edges":1e3}"#),
            ("lookahead", r#"{"style":"aggro"}"#),
            ("lookahead", r#"{"edges":18446744073709551616}"#),
            ("lookahead", "null"),
            ("lookahead", "[]"),
            ("lookahead", "[1,1]"),
            ("lookahead", ""),
            ("fable-v2.1", r#"{"edges":229}"#),
            ("fable-v2.1@456", r#"{"edges":457}"#),
        ] {
            assert_eq!(
                within(kind, budget),
                Err(RosterError::Budget),
                "{kind} {budget}"
            );
        }
    }

    #[test]
    fn only_searching_kinds_suppose_hidden_cards() {
        assert!(Roster::Lookahead.supposes());
        for name in ["fable-v2.1", "fable-v2.1@456"] {
            assert!(Roster::named(name).is_some_and(Roster::supposes));
        }
        assert!(!Roster::Basic.supposes());
        assert!(!Roster::Random.supposes());
    }
}
