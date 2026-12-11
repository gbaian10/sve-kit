//! Replan at every main action, going on from what the last think found wherever the board
//! that actually arose is one it foresaw.
//!
//! Reusing observations and answer rankings makes room for a longer think.

mod board;
mod profile;
mod replies;
mod search;
mod value;

use super::basic::main_choice;
use super::{BasicPolicy, Choice, Meter, PolicyFailure, Stop, Strategy, candidates};
use crate::game::player::{Hypothesis, QuestionShape, SubmissionKind, Viewer};
use alloc::collections::VecDeque;
use board::signature;
use profile::Weights;
use replies::ranked;
use search::{ActionKey, Places, Search, Tree, ends_turn};
use sve_battle_contract::Command as WireCommand;

/// Decisions the answer to one stop may rest on: those its think applies and those taken by
/// what it keeps of earlier thinks. A seat cannot be allowed more for a think.
const TURN_EDGES: u64 = 300;
/// Decisions one think applies at most, and the most a tree holds from think to think.
const THINK_EDGES: u64 = 228;
/// Answers one think lists for a question.
pub(super) const TURN_CANDIDATES: usize = 64;
/// Main actions in one turn after which the seat stops planning, so that an action which
/// can be repeated for nothing cannot hold the turn open.
const TURN_ACTIONS: u32 = 40;
/// Actions the rules may refuse or return in one turn before the seat stops planning it.
const TURN_REFUSALS: usize = 8;

/// The decision budget of a named fable-v2.1 strategy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Think {
    /// The original search.
    Standard,
    /// Up to 456 decisions per think.
    Edges456,
}

impl Think {
    pub(super) const fn edges(self) -> u64 {
        match self {
            Self::Standard => THINK_EDGES,
            Self::Edges456 => 456,
        }
    }
}

/// The most work a single answer can use, including work kept from prior thinks.
#[expect(
    clippy::integer_division,
    reason = "The allowance rounds down to whole decisions."
)]
const fn allowance(edges: u64) -> u64 {
    if edges > THINK_EDGES {
        edges.saturating_mul(TURN_EDGES) / THINK_EDGES
    } else {
        TURN_EDGES
    }
}

/// One seat's turn-planning strategy.
///
/// Main actions use [`BasicPolicy`] when speculation is unavailable.
#[derive(Debug)]
pub(super) struct FableV21 {
    viewer: Viewer,
    hypothesis: Option<Hypothesis>,
    seed: u64,
    thinks: u64,
    edges: u64,
    limit: usize,
    weights: Weights,
    fallback: BasicPolicy,
    turn: (Option<Viewer>, [u64; 2]),
    /// Main actions this seat was told were applied this turn.
    acted: u32,
    /// Main actions the rules refused or returned this turn: they would be again.
    banned: Vec<ActionKey>,
    /// Set for the rest of a turn in which the seat's answers stopped being taken.
    wary: bool,
    /// The board the last main action was chosen on, and that action.
    left: Option<(u64, ActionKey)>,
    /// Answers planned for the questions the action just given asks next.
    plan: VecDeque<(QuestionShape, Choice)>,
    stated: Option<Choice>,
    rejected_replies: Vec<Choice>,
    /// What the thinks of this turn have found of it so far.
    tree: Option<Tree>,
}

impl FableV21 {
    pub(super) const fn new(
        viewer: Viewer,
        hypothesis: Option<Hypothesis>,
        seed: u64,
        edges: u64,
        limit: usize,
    ) -> Self {
        Self {
            viewer,
            hypothesis,
            seed,
            thinks: 0,
            edges,
            limit,
            weights: Weights::BALANCED,
            fallback: BasicPolicy::new(viewer),
            turn: (None, [0; 2]),
            acted: 0,
            banned: Vec::new(),
            wary: false,
            left: None,
            plan: VecDeque::new(),
            stated: None,
            rejected_replies: Vec::new(),
            tree: None,
        }
    }

    /// Plan the rest of the turn from the stop's main action and choose its first action.
    fn think(&mut self, stop: &Stop<'_>) -> Option<Choice> {
        // The supposed game asks the stop's own question, so its answers are listed here.
        let listed = candidates(stop.question(), self.limit).ok()?;
        let line = if listed.choices.len() > 1 {
            let (mut tree, own, mut meter) = self.rooted(stop, &listed.choices)?;
            let mut search = Search {
                viewer: self.viewer,
                weights: &self.weights,
                limit: self.limit,
                banned: &self.banned,
                ceiling: self.edges,
                meter: &mut meter,
                places: Places::default(),
                leaned: false,
            };
            let answers = own.as_deref().unwrap_or(&listed.choices);
            let line = search.turn(&mut tree, answers, stop.observation());
            self.tree = Some(tree);
            line
        } else {
            None
        };
        let mut choices = listed.choices.into_iter();
        if let Some(line) = line {
            self.plan = line.replies.into();
            choices.nth(line.index)
        } else if choices.len() == 1 {
            choices.next().filter(|choice| self.allows(choice))
        } else {
            choices.find(|choice| ends_turn(choice) && self.allows(choice))
        }
    }

    /// The tree to search `stop` on, whose main actions are `listed`, and what the search
    /// may apply: the last think's tree from the node that foresaw the stop, with that
    /// node's own answers, or else a newly supposed game. `None` when none can be supposed.
    fn rooted(
        &mut self,
        stop: &Stop<'_>,
        listed: &[Choice],
    ) -> Option<(Tree, Option<Vec<Choice>>, Meter)> {
        let kept = self
            .tree
            .take()
            .and_then(|tree| tree.resume(self.viewer, stop, listed, self.limit));
        if let Some((tree, answers)) = kept {
            // What the tree holds was paid for by the thinks before.
            let left = self.edges.saturating_sub(tree.spent());
            return Some((tree, Some(answers), Meter::new(left)));
        }
        let seed = self.seed.wrapping_add(self.thinks);
        self.thinks = self.thinks.wrapping_add(1);
        let mut meter = Meter::new(self.edges);
        let root = stop
            .speculate(self.hypothesis.as_ref()?, seed, &mut meter)
            .ok()?;
        let tree = Tree::plant(root, stop.observation(), &self.weights);
        Some((tree, None, meter))
    }

    fn allows(&self, choice: &Choice) -> bool {
        ActionKey::of(choice).map_or_else(
            || !self.rejected_replies.contains(choice),
            |key| !self.banned.contains(&key),
        )
    }

    fn ban(&mut self, key: ActionKey) {
        if !self.banned.contains(&key) {
            self.banned.push(key);
        }
        self.wary |= self.banned.len() > TURN_REFUSALS;
    }

    fn recover(&self, question: &QuestionShape) -> Option<Choice> {
        self.end_phase(question).or_else(|| {
            candidates(question, self.limit)
                .ok()?
                .choices
                .into_iter()
                .find(|choice| self.allows(choice))
        })
    }

    fn end_phase(&self, question: &QuestionShape) -> Option<Choice> {
        let QuestionShape::ActionWindow(actions) = question else {
            return None;
        };
        // EndPhase may be outside the list of candidates searched for this question.
        let end = main_choice(actions.intents.last()?)?;
        (ends_turn(&end) && self.allows(&end)).then_some(end)
    }

    /// The answer planned for this question, or the likeliest one where none was.
    fn follow(&mut self, stop: &Stop<'_>) -> Option<Choice> {
        if let Some((question, choice)) = self.plan.pop_front() {
            if &question == stop.question() {
                return Some(choice);
            }
            self.plan.clear();
        }
        ranked(
            self.viewer,
            Some(stop.observation()),
            stop.question(),
            &self.weights,
            self.limit,
            1,
        )
        .into_iter()
        .next()
    }
}

impl Strategy for FableV21 {
    fn viewer(&self) -> Viewer {
        self.viewer
    }

    fn answer(&mut self, stop: &Stop<'_>) -> Result<WireCommand, PolicyFailure> {
        // The default answer also keeps the fallback's own count of the turn.
        let default = self.fallback.choose(stop.observation(), stop.question());
        let seen = stop.observation().turn;
        let turn = (seen.active, seen.elapsed_turns);
        if self.turn != turn {
            self.turn = turn;
            self.acted = 0;
            self.banned.clear();
            self.wary = false;
            self.left = None;
            self.rejected_replies.clear();
            self.tree = None;
        }
        let board = matches!(stop.question(), QuestionShape::ActionWindow(_)).then(|| {
            self.plan.clear();
            let current = signature(stop.observation());
            // A play that returned to this board could be chosen again on the next think.
            if let Some((previous, key)) = self.left.take()
                && previous == current
            {
                self.ban(key);
            }
            current
        });
        let proposed = match board {
            // BasicPolicy can keep attacking when an effect repeatedly readies followers.
            Some(_) if self.acted >= TURN_ACTIONS => self.end_phase(stop.question()),
            _ if self.wary => None,
            Some(_) => self.think(stop),
            None => self.follow(stop),
        };
        let bind = |choice| {
            if !self.allows(&choice) {
                return None;
            }
            Some((stop.command(&choice).ok()?, choice))
        };
        let (command, given) = if let Some(stated) = proposed.and_then(bind) {
            stated
        } else {
            let fallback = default
                .ok()
                .and_then(bind)
                .or_else(|| self.recover(stop.question()).and_then(bind));
            self.plan.clear();
            fallback.ok_or(PolicyFailure::NoSolution)?
        };
        if let Some(board) = board {
            self.left = ActionKey::of(&given).map(|key| (board, key));
        }
        self.stated = Some(given);
        Ok(command)
    }

    fn submitted(&mut self, _command: &WireCommand, result: SubmissionKind) {
        let Some(choice) = self.stated.take() else {
            return;
        };
        self.fallback.record_submission(&choice, result);
        let key = ActionKey::of(&choice);
        if result != SubmissionKind::Rejected {
            self.rejected_replies.clear();
        }
        match result {
            SubmissionKind::Applied => {
                self.acted = self.acted.saturating_add(u32::from(key.is_some()));
            }
            SubmissionKind::Cancelled => {
                self.plan.clear();
                if let Some(key) = key {
                    self.acted = self.acted.saturating_add(1);
                    self.left = None;
                    self.ban(key);
                }
            }
            SubmissionKind::Reverted => {
                self.plan.clear();
                if let Some((_, declaration)) = self.left.take() {
                    self.ban(declaration);
                }
            }
            SubmissionKind::Rejected => {
                self.plan.clear();
                if let Some(key) = key {
                    self.left = None;
                    self.ban(key);
                } else {
                    self.rejected_replies.push(choice);
                    self.wary = true;
                }
            }
            SubmissionKind::EngineFault => self.plan.clear(),
        }
    }
}
