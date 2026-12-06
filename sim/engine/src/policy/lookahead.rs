//! The smallest strategy that speculates: it tries each answer for one step and keeps the one
//! whose outcome it values most.

use super::{
    BasicPolicy, Candidates, Choice, Meter, PolicyFailure, Speculation, Standing, Stop, Strategy,
};
use crate::game::player::observation::{Observation, ObservedZone, PlayerObservation};
use crate::game::player::{Hypothesis, SpeculationError, SubmissionKind, Viewer};
use sve_battle_contract::Command as WireCommand;

/// Decisions one think may apply.
pub const THINK_EDGES: u64 = 5_000;
/// Answers one think lists for a question.
pub const THINK_CANDIDATES: usize = 64;
/// A won game outweighs every board; a lost one is its negative.
const WON: i64 = 1_000_000_000;
/// Main actions in one turn after which the seat stops speculating, so that an action which
/// can be repeated for nothing cannot hold the turn open.
const TURN_ACTIONS: u32 = 40;

/// What one think found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thought {
    /// The answers considered, in the shared stable order.
    pub candidates: Vec<Choice>,
    /// Whether the question admits answers that were not listed.
    pub partial: bool,
    /// The value of each answer's step, in the same order. `None` when the step did not
    /// reach the seat's next main action or the end, was returned to its origin, or was
    /// never taken because the budget ran out.
    pub scores: Vec<Option<i64>>,
    /// Position of the answer chosen: the highest value, the earliest among equals. `None`
    /// when no step had a value and the default answer was given instead.
    pub chosen: Option<usize>,
    /// What the think spent.
    pub meter: Meter,
}

/// A plain count of what both seats hold, seen from the observing seat: life, the cards on
/// the field with what they print, and the cards in hand.
#[must_use]
pub fn material(observation: &Observation) -> i64 {
    let side = |player: &PlayerObservation| {
        let mut value = player.resources.life.saturating_mul(100);
        for zone in &player.zones {
            match zone.kind {
                ObservedZone::Hand => {
                    let cards = i64::try_from(zone.count).unwrap_or(i64::MAX);
                    value = value.saturating_add(cards.saturating_mul(40));
                }
                ObservedZone::Field => {
                    for member in &zone.cards {
                        let stats = member.card.properties.state.as_ref();
                        let stats = stats.and_then(|state| state.stats);
                        let body = stats.map_or(0, |stats| stats.attack.saturating_add(stats.life));
                        value = value.saturating_add(body.saturating_mul(60).saturating_add(30));
                    }
                }
                ObservedZone::Deck
                | ObservedZone::EvolveDeck
                | ObservedZone::Ex
                | ObservedZone::Cemetery
                | ObservedZone::Banish
                | ObservedZone::Resolution
                | ObservedZone::Evolution
                | ObservedZone::Race
                | ObservedZone::Drive
                | ObservedZone::Trigger
                | ObservedZone::Equipment
                | ObservedZone::LimitBreak => {}
            }
        }
        value
    };
    let [first, second] = &observation.players;
    match observation.viewer {
        Viewer::P1 => side(first).saturating_sub(side(second)),
        Viewer::P2 => side(second).saturating_sub(side(first)),
    }
}

/// One seat's one-step strategy.
///
/// Where its seat chooses a main action it supposes the hidden cards once, from its
/// hypothesis and its own random stream, takes each listed action one step on a branch, to
/// where the seat next chooses one, and values the board its seat would then see. Every other
/// question, and every stop it cannot speculate on, it answers as [`BasicPolicy`] does;
/// given no hypothesis, that is every stop.
#[derive(Debug)]
pub struct Lookahead {
    viewer: Viewer,
    hypothesis: Option<Hypothesis>,
    seed: u64,
    thinks: u64,
    edges: u64,
    limit: usize,
    evaluate: fn(&Observation) -> i64,
    fallback: BasicPolicy,
    turn: (Option<Viewer>, [u64; 2]),
    /// Main actions this seat was told were applied this turn.
    acted: u32,
    /// Set for the rest of a turn in which an answer was not applied: the same answer would
    /// be valued the same again.
    wary: bool,
    stated: Option<Choice>,
    thought: Option<Thought>,
    refused: Option<SpeculationError>,
}

impl Lookahead {
    /// A strategy for `viewer` that supposes hidden cards from `hypothesis` on streams named
    /// by `seed`, values boards by [`material`] and spends at most [`THINK_EDGES`] decisions
    /// on at most [`THINK_CANDIDATES`] answers per stop.
    #[must_use]
    pub const fn new(viewer: Viewer, hypothesis: Option<Hypothesis>, seed: u64) -> Self {
        Self {
            viewer,
            hypothesis,
            seed,
            thinks: 0,
            edges: THINK_EDGES,
            limit: THINK_CANDIDATES,
            evaluate: material,
            fallback: BasicPolicy::new(viewer),
            turn: (None, [0; 2]),
            acted: 0,
            wary: false,
            stated: None,
            thought: None,
            refused: None,
        }
    }

    /// Lower the decision and candidate limits for one think.
    #[must_use]
    pub const fn limited(mut self, edges: u64, candidates: usize) -> Self {
        self.edges = if edges < THINK_EDGES {
            edges
        } else {
            THINK_EDGES
        };
        self.limit = if candidates < THINK_CANDIDATES {
            candidates
        } else {
            THINK_CANDIDATES
        };
        self
    }

    /// The same strategy valuing boards by `evaluate`, which is given its own seat's
    /// observation of a supposed game.
    #[must_use]
    pub const fn valuing(mut self, evaluate: fn(&Observation) -> i64) -> Self {
        self.evaluate = evaluate;
        self
    }

    /// What the last stop's think found; `None` when that stop was answered without one.
    #[must_use]
    pub const fn thought(&self) -> Option<&Thought> {
        self.thought.as_ref()
    }

    /// Why the last stop could not be speculated on, when it could not.
    #[must_use]
    pub const fn refused(&self) -> Option<&SpeculationError> {
        self.refused.as_ref()
    }

    fn value(&self, after: &Speculation) -> Option<i64> {
        match after.standing() {
            Standing::Finished { winner: None } => Some(0),
            Standing::Finished {
                winner: Some(winner),
            } => Some(if winner == self.viewer { WON } else { -WON }),
            Standing::Asked { .. } => after.observation().map(|seen| (self.evaluate)(&seen)),
            Standing::Fault => None,
        }
    }

    /// Value one step of each listed main action of the stop's question, which is also the
    /// supposed game's.
    fn think(&mut self, stop: &Stop<'_>) -> Result<Thought, SpeculationError> {
        let seed = self.seed.wrapping_add(self.thinks);
        self.thinks = self.thinks.wrapping_add(1);
        let mut meter = Meter::new(self.edges);
        let hypothesis = self.hypothesis.as_ref();
        let root = stop.speculate(
            hypothesis.ok_or(SpeculationError::Unavailable)?,
            seed,
            &mut meter,
        )?;
        // An action window the shared list cannot enumerate is answered by default.
        let listed = root.candidates(self.limit).unwrap_or(Candidates {
            choices: Vec::new(),
            partial: true,
        });
        let mut scores = Vec::with_capacity(listed.choices.len());
        for choice in &listed.choices {
            let taken = root.step(choice, &mut meter);
            scores.push(taken.and_then(|taken| {
                let applied = matches!(
                    taken.kind,
                    SubmissionKind::Applied | SubmissionKind::Cancelled
                );
                (applied && taken.settled && !taken.returned)
                    .then(|| self.value(&taken.after))
                    .flatten()
            }));
        }
        let mut chosen = None;
        for (index, score) in scores.iter().enumerate() {
            if let Some(score) = *score
                && chosen.is_none_or(|(_, best)| score > best)
            {
                chosen = Some((index, score));
            }
        }
        Ok(Thought {
            candidates: listed.choices,
            partial: listed.partial,
            scores,
            chosen: chosen.map(|(index, _)| index),
            meter,
        })
    }
}

impl Strategy for Lookahead {
    fn viewer(&self) -> Viewer {
        self.viewer
    }

    fn answer(&mut self, stop: &Stop<'_>) -> Result<WireCommand, PolicyFailure> {
        // The default answer also keeps the fallback's own count of the turn.
        let default = self.fallback.choose(stop.observation(), stop.question())?;
        let seen = stop.observation().turn;
        let turn = (seen.active, seen.elapsed_turns);
        if self.turn != turn {
            self.turn = turn;
            self.acted = 0;
            self.wary = false;
        }
        self.thought = None;
        self.refused = None;
        let mut choice = default;
        if !self.wary && self.acted < TURN_ACTIONS {
            match self.think(stop) {
                Ok(thought) => {
                    if let Some(found) = thought
                        .chosen
                        .and_then(|index| thought.candidates.get(index))
                    {
                        choice = found.clone();
                    }
                    self.thought = Some(thought);
                }
                Err(refusal) => self.refused = Some(refusal),
            }
        }
        // The two views of one question disagree when the contract cannot say the choice.
        let command = stop
            .command(&choice)
            .map_err(|_unstated| PolicyFailure::InvalidQuestion)?;
        self.stated = Some(choice);
        Ok(command)
    }

    fn submitted(&mut self, _command: &WireCommand, result: SubmissionKind) {
        let Some(choice) = self.stated.take() else {
            return;
        };
        self.fallback.record_submission(&choice, result);
        if result != SubmissionKind::Applied {
            self.wary = true;
            return;
        }
        if matches!(choice, Choice::MainAction { .. }) {
            self.acted = self.acted.saturating_add(1);
        }
    }
}
