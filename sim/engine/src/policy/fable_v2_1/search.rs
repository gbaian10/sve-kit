//! Reuse a turn search when its hypothetical observation matches the actual stop.
//! Keep other observations with the same digest so one can take over after pruning.

use super::allowance;
use super::board::{Board, signature};
use super::profile::Weights;
use super::replies::{only, ranked, reads_board};
use super::value::settled;
use crate::game::player::observation::{CardState, Observation, ObservedZone};
use crate::game::player::{
    Answer, AttackTarget, DecisionShape, EvolutionQuestion, MainActionAnswer, MainIntentKind,
    ObjectHandle, QuestionShape, SubmissionKind, Viewer,
};
use crate::policy::basic::reply;
use crate::policy::speculation::Closed;
use crate::policy::{Choice, Meter, Speculation, Standing, Stop};
use alloc::collections::BTreeMap;
use core::mem;

/// A won game outweighs every board; a lost one is its negative.
pub(super) const WON: i64 = 1_000_000_000;
/// A drawn game is taken over nothing but a loss.
pub(super) const DRAWN: i64 = -100_000;
const MAX_BOARD_VALUE: i64 = WON.saturating_div(2);
/// The line of a node that no step from the root is known to lead to.
const ASTRAY: usize = usize::MAX;
/// How many answers of a node were tried, once every one was.
const ALL: usize = usize::MAX;

/// A main action as the seat can name it across stops of one turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ActionKey {
    kind: u8,
    source: Option<ObjectHandle>,
    line: u64,
    target: Option<AttackTarget>,
}

impl ActionKey {
    pub(super) fn of(choice: &Choice) -> Option<Self> {
        let Choice::MainAction { intent, answer } = choice else {
            return None;
        };
        let target = match answer {
            MainActionAnswer::Attack(target) => Some(target.clone()),
            MainActionAnswer::None => None,
        };
        let (kind, source, line) = match &intent.kind {
            MainIntentKind::Play { card } => (0, Some(card.handle.clone()), 0),
            MainIntentKind::Attack { attacker, .. } => (1, Some(attacker.handle.clone()), 0),
            MainIntentKind::Evolve { holder, line, .. } => (2, Some(holder.handle.clone()), *line),
            MainIntentKind::Activate { holder, line, .. } => {
                (3, Some(holder.handle.clone()), *line)
            }
            MainIntentKind::EndPhase => (4, None, 0),
        };
        Some(Self {
            kind,
            source,
            line,
            target,
        })
    }
}

/// Whether `choice` attacks the other seat's leader.
pub(super) const fn strikes(choice: &Choice) -> bool {
    matches!(
        choice,
        Choice::MainAction {
            answer: MainActionAnswer::Attack(AttackTarget::Leader(_)),
            ..
        }
    )
}

/// Whether the followers that may attack the other seat's leader have the attack to end
/// the game between them.
fn reaches<'choice>(seen: &Observation, attacks: impl Iterator<Item = &'choice Choice>) -> bool {
    let board = Board::read(seen);
    let mut strikers: Vec<&ObjectHandle> = Vec::new();
    let mut power = 0_i64;
    for choice in attacks {
        if let Choice::MainAction { intent, .. } = choice
            && let MainIntentKind::Attack { attacker, .. } = &intent.kind
            && !strikers.contains(&&attacker.handle)
        {
            strikers.push(&attacker.handle);
            let attack = board
                .mine
                .unit(&attacker.handle)
                .map_or(0, |unit| unit.attack);
            power = power.saturating_add(attack);
        }
    }
    power >= board.theirs.life
}

// A card the action just moved into the relevant zone needs a fresh observation.
fn foreseen(question: &QuestionShape, seen: &Observation) -> bool {
    let (selection, zone) = match question {
        QuestionShape::Decision(DecisionShape::Targets(selection)) => {
            (selection, ObservedZone::Field)
        }
        QuestionShape::Decision(
            DecisionShape::CostMaterials(selection)
            | DecisionShape::Discard {
                cards: selection, ..
            },
        ) => (selection, ObservedZone::Hand),
        QuestionShape::Decision(_)
        | QuestionShape::ActionWindow(_)
        | QuestionShape::Opening(_)
        | QuestionShape::Closing(_)
        | QuestionShape::Evolution(_) => return false,
    };
    selection.members.iter().all(|member| {
        member.object.as_ref().is_none_or(|handle| {
            seen.players
                .iter()
                .flat_map(|player| &player.zones)
                .filter(|held| held.kind == zone)
                .flat_map(|held| &held.cards)
                .any(|held| &held.card.handle == handle)
        })
    })
}

pub(super) const fn ends_turn(choice: &Choice) -> bool {
    matches!(
        choice,
        Choice::MainAction { intent, .. } if matches!(intent.kind, MainIntentKind::EndPhase)
    )
}

/// What tells an action from the others of its stop, with copies of one card told as one:
/// they lead to the same board.
#[derive(PartialEq, Eq)]
struct Twin<'stop> {
    kind: u8,
    line: u64,
    card: &'stop str,
    face: u64,
    /// A card's state covers everything that differs between two copies on the field.
    state: Option<&'stop CardState>,
    target: Option<&'stop AttackTarget>,
}

impl<'stop> Twin<'stop> {
    fn of(choice: &'stop Choice) -> Option<Self> {
        let Choice::MainAction { intent, answer } = choice else {
            return None;
        };
        let (kind, card, line) = match &intent.kind {
            MainIntentKind::Play { card } => (0, card, 0),
            MainIntentKind::Attack { attacker, .. } => (1, attacker, 0),
            MainIntentKind::Evolve { holder, line, .. } => (2, holder, *line),
            MainIntentKind::Activate { holder, line, .. } => (3, holder, *line),
            MainIntentKind::EndPhase => return None,
        };
        let target = match answer {
            MainActionAnswer::Attack(target) => Some(target),
            MainActionAnswer::None => None,
        };
        Some(Self {
            kind,
            line,
            card: &card.properties.card,
            face: card.properties.face,
            state: card.properties.state.as_ref(),
            target,
        })
    }
}

/// Whether two lists offer the same main actions in the same order. An action is told by
/// what it does: its id belongs to the question that offered it, and a supposed game asks
/// its own.
fn alike(ours: &[Choice], theirs: &[Choice]) -> bool {
    ours.len() == theirs.len()
        && ours.iter().zip(theirs).all(|pair| match pair {
            (
                Choice::MainAction { intent, answer },
                Choice::MainAction {
                    intent: other,
                    answer: given,
                },
            ) => intent.kind == other.kind && answer == given,
            (
                Choice::MainAction { .. }
                | Choice::Decision(_)
                | Choice::Evolution(_)
                | Choice::Opening(_)
                | Choice::Closing(_),
                _,
            ) => false,
        })
}

// Copies share a preference because they have the same printed action.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Asker {
    kind: u8,
    line: u64,
    card: String,
    face: u64,
}

impl Asker {
    fn of(twin: &Twin<'_>) -> Self {
        Self {
            kind: twin.kind,
            line: twin.line,
            card: twin.card.to_owned(),
            face: twin.face,
        }
    }

    fn is(&self, twin: &Twin<'_>) -> bool {
        self.kind == twin.kind
            && self.line == twin.line
            && self.face == twin.face
            && self.card == twin.card
    }
}

/// A kind of question whose ranked answers keep the meaning of their places from board to
/// board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    Decision(mem::Discriminant<DecisionShape>),
    Evolution(mem::Discriminant<EvolutionQuestion>),
}

/// An answer to the forking question of an action: the kind of question and the answer's
/// place among the ranked ones.
type Taken = (Asked, usize);

/// Where an action stands with its forking question: the first the seat is asked that has
/// several answers.
#[derive(Clone, Copy)]
enum Fork {
    /// It is still to come; the one place to take there, when the card told one before.
    Ahead(Option<Taken>),
    /// It was answered; the place taken, where places keep their meaning.
    Behind(Option<Taken>),
}

// A deck search can offer an entirely different set of cards at the same rank.
const fn placed(question: &QuestionShape) -> Option<Asked> {
    match question {
        QuestionShape::Decision(DecisionShape::Search(_))
        | QuestionShape::ActionWindow(_)
        | QuestionShape::Opening(_)
        | QuestionShape::Closing(_) => None,
        QuestionShape::Decision(shape) => Some(Asked::Decision(mem::discriminant(shape))),
        QuestionShape::Evolution(shape) => Some(Asked::Evolution(mem::discriminant(shape))),
    }
}

/// The place the best of `ways` took at the action's forking question, when the ways took
/// different ones.
fn winning(ways: &[Valued]) -> Option<Taken> {
    let best = ways.iter().reduce(|kept, other| {
        if other.value > kept.value {
            other
        } else {
            kept
        }
    })?;
    let taken = best.outcome.taken?;
    ways.iter()
        .any(|way| {
            way.outcome
                .taken
                .is_some_and(|other| other.0 == taken.0 && other.1 != taken.1)
        })
        .then_some(taken)
}

/// What ties a step to a comparison of an action's ways, by the comparison's number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tie {
    /// Its ways told no place, and no place told was taken alone.
    Free,
    /// The ways of its action were the comparison.
    Taught(usize),
    /// Its action was tried at the one place the comparison told.
    Rests(usize),
}

/// Decisions of the comparisons in `taught` that none of `ties` is a way of any more while
/// one still rests on them: a step kept is charged what told its one place.
fn owed(ties: impl Iterator<Item = Tie>, taught: &[u64]) -> u64 {
    let mut held = vec![false; taught.len()];
    let mut rested = vec![false; taught.len()];
    for tie in ties {
        let (marks, number) = match tie {
            Tie::Free => continue,
            Tie::Taught(number) => (&mut held, number),
            Tie::Rests(number) => (&mut rested, number),
        };
        if let Some(mark) = marks.get_mut(number) {
            *mark = true;
        }
    }
    taught
        .iter()
        .zip(held)
        .zip(rested)
        .filter(|((_, held), rested)| *rested && !held)
        .fold(0, |sum, ((cost, _), _)| sum.saturating_add(*cost))
}

// Each think learns fresh preferences from its own metered comparisons.
#[derive(Default)]
pub(super) struct Places(Vec<(Asker, Taken, usize)>);

impl Places {
    /// The place an action of the card told, and the number of the comparison that told it.
    fn preferred(&self, action: &Choice) -> Option<(Taken, usize)> {
        let twin = Twin::of(action)?;
        self.0
            .iter()
            .find(|(asker, _, _)| asker.is(&twin))
            .map(|(_, taken, number)| (*taken, *number))
    }

    // Only the first two ranks are comparable to what a deep search would try.
    fn learn(&mut self, action: &Choice, ways: &[Valued], number: usize) -> bool {
        let kept = winning(ways).filter(|(_, place)| *place <= 1);
        let Some((twin, taken)) = Twin::of(action).zip(kept) else {
            return false;
        };
        if let Some(known) = self.0.iter_mut().find(|(asker, _, _)| asker.is(&twin)) {
            (known.1, known.2) = (taken, number);
        } else {
            self.0.push((Asker::of(&twin), taken, number));
        }
        true
    }
}

/// Where a supposed game stood once an action was carried out.
enum Reached {
    /// The seat chooses its next main action.
    Main,
    /// The turn went to the other seat.
    Passed,
    /// The game ended.
    Finished(Option<Viewer>),
}

struct Outcome {
    after: Speculation,
    /// The seat's own answers on the way, each with the question it answered.
    replies: Vec<(QuestionShape, Choice)>,
    reached: Reached,
    /// The place taken at the action's forking question, where it has one to tell.
    taken: Option<Taken>,
}

/// An outcome with the value of ending the turn on it.
struct Valued {
    outcome: Outcome,
    value: i64,
    /// The digest of its board and what the seat sees there, when the seat may go on from it.
    board: Option<(u64, Observation)>,
}

/// One way an action was carried out from a node.
#[derive(Debug)]
struct Step {
    /// Position of the action among the node's answers.
    index: usize,
    /// The seat's own answers on the way, each with the question it answered.
    replies: Vec<(QuestionShape, Choice)>,
    /// The value of ending the turn once it is carried out.
    value: i64,
    /// Whether it won the game: its value then counts the actions from the root.
    won: bool,
    /// The node it leads to, where the seat may go on from it.
    to: Option<usize>,
    /// Decisions the action took in every way tried, charged to the first way kept.
    cost: u64,
    /// Whether the action was tried as a root's are: every way a step of its own.
    wide: bool,
    /// The comparison its action's ways were, or the one that told its one place.
    tie: Tie,
}

impl Step {
    /// The step's value as the last of `depth` actions.
    fn worth(&self, depth: u32) -> i64 {
        if self.won {
            // The shortest way to a win is the one to take.
            WON.saturating_sub(i64::from(depth))
        } else {
            self.value
        }
    }

    /// Whether the step says all there is to find of its action from a root: one way of
    /// every way tried, or the one way of an action that asked the seat nothing.
    const fn told(&self) -> bool {
        self.wide || self.replies.is_empty()
    }
}

/// A point of the turn the seat can end it at.
#[derive(Debug)]
struct Node {
    game: Speculation,
    /// The digest of its board, and what the seat sees there.
    board: u64,
    seen: Observation,
    value: i64,
    /// The line it was first reached on, and after how many actions.
    track: usize,
    depth: u32,
    steps: Vec<Step>,
    /// Its answers before this position have been tried.
    tried: usize,
}

impl Node {
    /// What a search opens first is highest.
    fn order(&self, depth_cost: i64) -> i64 {
        self.value
            .saturating_sub(i64::from(self.depth).saturating_mul(depth_cost))
    }
}

/// The action a search chose and how to carry it out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Line {
    /// Position of the action among the root's answers.
    pub(super) index: usize,
    /// The answers that completed it.
    pub(super) replies: Vec<(QuestionShape, Choice)>,
    /// The best value found at or under it.
    pub(super) value: i64,
}

pub(super) struct Search<'think> {
    pub(super) viewer: Viewer,
    pub(super) weights: &'think Weights,
    pub(super) limit: usize,
    pub(super) banned: &'think [ActionKey],
    /// The most decisions one think may apply.
    pub(super) ceiling: u64,
    pub(super) meter: &'think mut Meter,
    /// What the actions this think carried out told of their cards' answers.
    pub(super) places: Places,
    /// Whether the action carried out last was tried at the one place its card told.
    pub(super) leaned: bool,
}

pub(super) const fn carried(kind: Option<SubmissionKind>) -> bool {
    matches!(
        kind,
        Some(SubmissionKind::Applied | SubmissionKind::Cancelled)
    )
}

fn knob(value: i64) -> usize {
    usize::try_from(value).unwrap_or(0)
}

fn board_value(seen: &Observation, weights: &Weights) -> i64 {
    // Large DSL stat changes must never be mistaken for settled wins.
    settled(&Board::read(seen), weights).clamp(MAX_BOARD_VALUE.saturating_neg(), MAX_BOARD_VALUE)
}

impl Search<'_> {
    fn options(
        &self,
        game: &Speculation,
        question: &QuestionShape,
        before: Option<&Observation>,
        allowance: usize,
        alone: Option<usize>,
    ) -> (Vec<Choice>, bool) {
        // Reuse the earlier stats when possible because observing costs more than a decision.
        let earlier = before.filter(|seen| foreseen(question, seen));
        let now = if earlier.is_none() && reads_board(question) {
            game.observe_position()
        } else {
            None
        };
        let wanted = alone.map_or(allowance, |place| place.saturating_add(1));
        // A second answer tells that there are several, even where one is tried.
        let mut options = ranked(
            self.viewer,
            earlier.or(now.as_ref()),
            question,
            self.weights,
            self.limit,
            wanted.max(2),
        );
        let several = options.len() > 1;
        if let Some(place) = alone {
            // Where the question has fewer answers than when the card told its place, the
            // last one stands for it.
            options.drain(..place.min(options.len().saturating_sub(1)));
            options.truncate(1);
        } else {
            options.truncate(wanted.max(1));
        }
        (options, several)
    }

    /// Settle the action using at most `allowance` branches for the seat's own answers.
    fn drive(
        &mut self,
        mut game: Speculation,
        mut replies: Vec<(QuestionShape, Choice)>,
        mut allowance: usize,
        before: Option<&Observation>,
        mut fork: Fork,
        out: &mut Vec<Outcome>,
    ) {
        let pass = Choice::Decision(Answer::Quick(None));
        loop {
            let reached = match game.position() {
                Ok((_, false)) => None,
                Ok((actor, true)) if actor == self.viewer => Some(Reached::Main),
                Ok((_, true)) => Some(Reached::Passed),
                Err(Closed::Finished(winner)) => Some(Reached::Finished(winner)),
                Err(Closed::Fault) => return,
            };
            if let Some(reached) = reached {
                out.push(Outcome {
                    after: game,
                    replies,
                    reached,
                    taken: match fork {
                        Fork::Behind(taken) => taken,
                        Fork::Ahead(_) => None,
                    },
                });
                return;
            }
            // Most stops between two main actions are Quick windows, which a supposed game
            // can pass without laying its options out.
            match game.advance(&pass, self.meter) {
                Some(SubmissionKind::Applied | SubmissionKind::Cancelled) => continue,
                Some(SubmissionKind::Rejected) => {}
                Some(SubmissionKind::Reverted | SubmissionKind::EngineFault) | None => return,
            }
            let Standing::Asked { actor, question } = game.standing() else {
                return;
            };
            if actor != self.viewer {
                let Ok(Some(choice)) = reply(actor, &question) else {
                    return;
                };
                if !carried(game.advance(&choice, self.meter)) {
                    return;
                }
                continue;
            }
            let kind = placed(&question);
            // The one place to take if this is the forking question and the card told a
            // place for its kind.
            let alone = match fork {
                Fork::Ahead(Some((asked, place))) if Some(asked) == kind => Some(place),
                Fork::Ahead(_) | Fork::Behind(_) => None,
            };
            // A question with one answer has no use for the board.
            let (options, several) = only(&question, self.limit).map_or_else(
                || self.options(&game, &question, before, allowance, alone),
                |answer| (vec![answer], false),
            );
            let forking = several && matches!(fork, Fork::Ahead(_));
            if forking && alone.is_some() {
                allowance = 1;
                self.leaned = true;
            }
            let Some((first, others)) = options.split_first() else {
                return;
            };
            let met = move |place: usize| {
                if forking {
                    Fork::Behind(kind.map(|kind| (kind, place)))
                } else {
                    fork
                }
            };
            for (place, other) in others.iter().enumerate() {
                let mut side = game.branch(self.meter);
                if carried(side.advance(other, self.meter)) {
                    let mut taken = replies.clone();
                    taken.push((question.clone(), other.clone()));
                    let aside = met(place.saturating_add(1));
                    self.drive(side, taken, 1, before, aside, out);
                }
            }
            fork = met(alone.unwrap_or(0));
            allowance = allowance.saturating_sub(others.len()).max(1);
            if !carried(game.advance(first, self.meter)) {
                return;
            }
            replies.push((question, first.clone()));
        }
    }

    fn perform(
        &mut self,
        origin: &Speculation,
        seen: Option<&Observation>,
        action: &Choice,
        breadth: usize,
        prefer: Option<Taken>,
    ) -> Vec<Outcome> {
        let mut out = Vec::new();
        self.leaned = false;
        if self.meter.left() == 0 {
            return out;
        }
        let mut after = origin.branch(self.meter);
        if carried(after.advance(action, self.meter)) {
            let fork = Fork::Ahead(prefer);
            self.drive(after, Vec::new(), breadth.max(1), seen, fork, &mut out);
        }
        out
    }

    /// The value of ending the turn on what `outcome` reached after `depth` actions.
    fn appraise(&self, outcome: Outcome, depth: u32) -> Option<Valued> {
        // Most scored positions are never expanded, so skip the CPU cost of listing their questions.
        let (value, board) = match outcome.reached {
            Reached::Finished(Some(winner)) if winner == self.viewer => {
                // The shortest way to a win is the one to take.
                (WON.saturating_sub(i64::from(depth)), None)
            }
            Reached::Finished(Some(_)) => (WON.saturating_neg(), None),
            Reached::Finished(None) => (DRAWN, None),
            Reached::Main => {
                let seen = outcome.after.observe_position()?;
                let value = board_value(&seen, self.weights);
                (value, Some((signature(&seen), seen)))
            }
            Reached::Passed => {
                let seen = outcome.after.observe_position()?;
                (board_value(&seen, self.weights), None)
            }
        };
        Some(Valued {
            outcome,
            value,
            board,
        })
    }

    fn barred(&self, choice: &Choice) -> bool {
        ActionKey::of(choice).is_some_and(|key| self.banned.contains(&key))
    }

    /// A verified win needs no further search. Keep completed prefixes if it uses our last edge.
    fn storm(
        &mut self,
        root: &Speculation,
        listed: &[Choice],
        completed: &mut Option<Line>,
    ) -> Option<Line> {
        let index = listed
            .iter()
            .position(|choice| strikes(choice) && !self.barred(choice))?;
        let mut outcome = self
            .perform(root, None, listed.get(index)?, 1, None)
            .pop()?;
        let replies = mem::take(&mut outcome.replies);
        let mut depth = 1_u32;
        let mut best = None;
        loop {
            let value = match outcome.reached {
                Reached::Finished(Some(winner)) if winner == self.viewer => {
                    let value = WON.saturating_sub(i64::from(depth));
                    return Some(Line {
                        index,
                        replies,
                        value,
                    });
                }
                Reached::Finished(Some(_)) => Some(WON.saturating_neg()),
                Reached::Finished(None) => Some(DRAWN),
                Reached::Main | Reached::Passed => outcome
                    .after
                    .observe_position()
                    .map(|seen| board_value(&seen, self.weights)),
            };
            best = best.max(value);
            if self.meter.left() == 0 || !matches!(outcome.reached, Reached::Main) {
                break;
            }
            let Some(next_outcome) =
                outcome
                    .after
                    .candidates(self.limit)
                    .ok()
                    .and_then(|answers| {
                        let next = answers.choices.iter().find(|choice| strikes(choice))?;
                        self.perform(&outcome.after, None, next, 1, None).pop()
                    })
            else {
                break;
            };
            outcome = next_outcome;
            depth = depth.saturating_add(1);
        }
        *completed = best.map(|value| Line {
            index,
            replies,
            value,
        });
        None
    }

    /// Search the turn from the root of `tree`, whose answers are `listed` and whose board
    /// is `seen`, and choose its next action.
    pub(super) fn turn(
        &mut self,
        tree: &mut Tree,
        listed: &[Choice],
        seen: &Observation,
    ) -> Option<Line> {
        #[cfg(debug_assertions)]
        let retained_on_entry = tree.spent();
        let mut completed = None;
        let win = if reaches(
            seen,
            listed
                .iter()
                .filter(|choice| strikes(choice) && !self.barred(choice)),
        ) && let Some(root) = tree.nodes.first()
        {
            // A win in reach is looked for whatever the tree has taken: nothing of the look
            // is kept in the tree, so it has all one think may apply, short of taking the
            // answer past what it may rest on.
            let lent = self.meter.budget;
            self.meter.budget = self
                .ceiling
                .min(allowance(self.ceiling).saturating_sub(tree.spent()));
            let found = self.storm(&root.game, listed, &mut completed);
            let charged = self.meter.edges.saturating_add(self.meter.faults);
            self.meter.budget = lent.max(charged);
            found
        } else {
            None
        };
        #[cfg(debug_assertions)]
        let budget_before_refunds = self.meter.budget;
        #[cfg(debug_assertions)]
        let lethal_probe_cost = self.meter.edges.saturating_add(self.meter.faults);
        let answer = win.or_else(|| {
            self.begin(tree, listed);
            // A line that wins needs no better one.
            while self.meter.left() > 0 && !tree.won() && self.open(tree) {}
            if self.meter.left() > 0 {
                completed = None;
            }
            let pass = listed
                .iter()
                .any(|choice| ends_turn(choice) && !self.barred(choice))
                .then(|| tree.nodes.first().map(|root| root.value))
                .flatten();
            tree.choose(pass, completed)
        });
        #[cfg(debug_assertions)]
        self.assert_budget(
            tree,
            retained_on_entry,
            budget_before_refunds,
            lethal_probe_cost,
        );
        answer
    }

    #[cfg(debug_assertions)]
    fn assert_budget(
        &self,
        tree: &Tree,
        retained_on_entry: u64,
        budget_before_refunds: u64,
        lethal_probe_cost: u64,
    ) {
        // The budget cap can hide refunds, so credited refunds bound retained work from above.
        let credited = self.meter.budget.saturating_sub(budget_before_refunds);
        let retained_upper = retained_on_entry.saturating_sub(credited);
        let charged = self.meter.edges.saturating_add(self.meter.faults);
        let spent = tree.spent();
        debug_assert!(
            spent <= self.ceiling,
            "a tree holds more decisions than one think may apply"
        );
        let allowance = allowance(self.ceiling);
        debug_assert!(
            spent.saturating_add(lethal_probe_cost) <= allowance
                && retained_upper.saturating_add(charged) <= allowance,
            "retained and newly applied decisions exceed the seat allowance"
        );
    }

    /// The answers of a stop that are worth trying: one of every set of copies and, at the
    /// root, none the rules refused this turn.
    fn tellable(&self, answers: &[Choice], root: bool) -> Vec<usize> {
        let mut twins = Vec::new();
        let mut kept = Vec::new();
        for (index, action) in answers.iter().enumerate() {
            if root && self.barred(action) {
                continue;
            }
            let Some(told) = Twin::of(action).filter(|told| !twins.contains(told)) else {
                continue;
            };
            twins.push(told);
            kept.push(index);
        }
        kept
    }

    /// Try every action of the root in every way its questions are answered: each way is a
    /// line of its own. What an earlier think found of the root is kept where it says as
    /// much.
    fn begin(&mut self, tree: &mut Tree, listed: &[Choice]) {
        let chosen = self.tellable(listed, true);
        self.forgetting(tree, |tree| {
            tree.trim();
            // An action that leaves the board as it was is no step of any line: taken for
            // one, it would be chosen again at the stop it leads back to.
            tree.shed(|step| chosen.contains(&step.index) && step.to != Some(0));
            tree.prune();
        });
        for index in chosen {
            let Some((root, action)) = tree.nodes.first().zip(listed.get(index)) else {
                break;
            };
            if root
                .steps
                .iter()
                .any(|step| step.index == index && step.told())
            {
                continue;
            }
            if self.meter.left() == 0 {
                break;
            }
            let before = self.meter.left();
            let outcomes = self.perform(
                &root.game,
                Some(&root.seen),
                action,
                knob(self.weights.root_breadth),
                None,
            );
            // Faulted branches consume budget alongside successful branches of this action.
            let cost = before.saturating_sub(self.meter.left());
            let cut = self.meter.left() == 0;
            let ways: Vec<Valued> = outcomes
                .into_iter()
                .filter_map(|outcome| self.appraise(outcome, 1))
                .filter(|valued| !tree.returns(valued))
                .collect();
            let tie = if cut {
                Tie::Free
            } else {
                self.taught(tree, action, &ways, cost)
            };
            if cut && ways.is_empty() {
                // The one way an earlier think kept is better than none.
                break;
            }
            let replaced = self.forgetting(tree, |tree| tree.shed(|step| step.index != index));
            let mut charge = cost;
            for valued in ways {
                // Ways the decisions ran out on may be missing: the next think tries again.
                tree.place(0, index, valued, mem::take(&mut charge), !cut, tie);
            }
            if replaced {
                // Budget recovered from the old route is available to the remaining root actions.
                self.forgetting(tree, Tree::prune);
            }
        }
        if let Some(root) = tree.nodes.first_mut() {
            // Lines stand in the order of the root's answers, as they are tried.
            root.steps.sort_by_key(|step| step.index);
            // Which of a root's answers are still to be tried is told by its steps.
            root.tried = ALL;
        }
        tree.retrack(self.weights.depth_cost);
    }

    // Removing a step can leave its comparison charged through another step.
    fn forgetting<Told>(
        &mut self,
        tree: &mut Tree,
        forget: impl FnOnce(&mut Tree) -> Told,
    ) -> Told {
        let held = tree.spent();
        let told = forget(tree);
        self.meter.budget = self
            .meter
            .budget
            .saturating_add(held.saturating_sub(tree.spent()))
            .min(self.ceiling);
        told
    }

    /// Keep the place the `ways` of `action` told of its card, with what telling it took.
    fn taught(&mut self, tree: &mut Tree, action: &Choice, ways: &[Valued], cost: u64) -> Tie {
        let number = tree.taught.len();
        if self.places.learn(action, ways, number) {
            tree.taught.push(cost);
            Tie::Taught(number)
        } else {
            Tie::Free
        }
    }

    /// Every way `action` comes out at `origin`, `depth` actions from the root.
    fn ways(
        &mut self,
        origin: &Node,
        action: &Choice,
        depth: u32,
        prefer: Option<Taken>,
    ) -> Vec<Valued> {
        let breadth = knob(self.weights.deep_breadth);
        self.perform(&origin.game, Some(&origin.seen), action, breadth, prefer)
            .into_iter()
            .filter_map(|outcome| self.appraise(outcome, depth))
            .collect()
    }

    /// Open the most promising unsearched node. `false` when none is left.
    fn open(&mut self, tree: &mut Tree) -> bool {
        let depth_cost = self.weights.depth_cost;
        let next = tree
            .nodes
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(position, node)| {
                node.track != ASTRAY
                    && node.tried != ALL
                    && tree.first_by_digest.get(&node.board) == Some(position)
            })
            .max_by_key(|(position, node)| {
                // Among equals the node reached first is opened first.
                (node.order(depth_cost), usize::MAX.saturating_sub(*position))
            })
            .map(|(position, _)| position);
        let Some((position, node)) =
            next.and_then(|position| Some((position, tree.nodes.get_mut(position)?)))
        else {
            return false;
        };
        let Ok(answers) = node.game.candidates(self.limit) else {
            node.tried = ALL;
            return true;
        };
        let start = node.tried;
        let depth = node.depth.saturating_add(1);
        let mut tried = ALL;
        for index in self.tellable(&answers.choices, false) {
            if index < start {
                continue;
            }
            // Nodes are only ever added, so the one being opened stays where it is.
            let Some((origin, action)) = tree.nodes.get(position).zip(answers.choices.get(index))
            else {
                break;
            };
            if self.meter.left() == 0 {
                tried = index;
                break;
            }
            let before = self.meter.left();
            let prefer = self.places.preferred(action);
            let mut ways = self.ways(origin, action, depth, prefer.map(|(taken, _)| taken));
            let mut rested = prefer.filter(|_| self.leaned).map(|(_, number)| number);
            if rested.is_some() && ways.iter().all(|valued| tree.returns(valued)) {
                // An action with no step kept would be left tried on the word of a comparison
                // nothing charges for, so it is tried again as one no card told of.
                ways = self.ways(origin, action, depth, None);
                rested = None;
            }
            let cost = before.saturating_sub(self.meter.left());
            let tie = match rested {
                Some(number) => Tie::Rests(number),
                // Ways the decisions ran out on tell nothing of the ones they left out.
                None if self.meter.left() > 0 => self.taught(tree, action, &ways, cost),
                None => Tie::Free,
            };
            let best = ways.into_iter().reduce(|kept, other| {
                if other.value > kept.value {
                    other
                } else {
                    kept
                }
            });
            if let Some(valued) = best.filter(|valued| !tree.returns(valued)) {
                tree.place(position, index, valued, cost, false, tie);
            }
            if self.meter.left() == 0 {
                // The answer may have been cut short: the next think tries it again.
                tried = index;
                break;
            }
        }
        if let Some(opened) = tree.nodes.get_mut(position) {
            opened.tried = tried;
        }
        true
    }
}

/// What the thinks of one turn have found of it. The first node is the root: the stop the
/// seat is at.
#[derive(Debug)]
pub(super) struct Tree {
    nodes: Vec<Node>,
    /// The first surviving position for each digest.
    first_by_digest: BTreeMap<u64, usize>,
    /// The best value found at or under each step of the root.
    lines: Vec<i64>,
    /// What each comparison that told a card's place took, by its number.
    taught: Vec<u64>,
}

impl Tree {
    /// A tree of the supposed game `game` alone, which shows the seat `seen`.
    pub(super) fn plant(game: Speculation, seen: &Observation, weights: &Weights) -> Self {
        let board = signature(seen);
        Self {
            nodes: vec![Node {
                game,
                board,
                seen: seen.clone(),
                value: board_value(seen, weights),
                track: ASTRAY,
                depth: 0,
                steps: Vec::new(),
                tried: 0,
            }],
            first_by_digest: BTreeMap::from([(board, 0)]),
            lines: Vec::new(),
            taught: Vec::new(),
        }
    }

    /// The tree with the node that foresaw `stop` as its root, when one did, and that node's
    /// own answers, which stand in the order of `listed`: the node offers the stop's main
    /// actions and shows the seat everything the stop shows. A node that differs in anything
    /// the seat can see has supposed something the game did not do.
    pub(super) fn resume(
        mut self,
        viewer: Viewer,
        stop: &Stop<'_>,
        listed: &[Choice],
        limit: usize,
    ) -> Option<(Self, Vec<Choice>)> {
        let seen = stop.observation();
        let position = self.matching_node(signature(seen), seen)?;
        let node = self.nodes.get(position)?;
        if !matches!(node.game.position(), Ok((actor, true)) if actor == viewer) {
            return None;
        }
        let answers = node.game.candidates(limit).ok()?.choices;
        if !alike(&answers, listed) {
            return None;
        }
        self.nodes.swap(0, position);
        for step in self.nodes.iter_mut().flat_map(|each| &mut each.steps) {
            step.to = step.to.map(|to| {
                if to == 0 {
                    position
                } else if to == position {
                    0
                } else {
                    to
                }
            });
        }
        let nodes_before_prune = self.nodes.len();
        self.prune();
        if position != 0 && self.nodes.len() == nodes_before_prune {
            // Pruning only reindexes when it removes a node.
            self.rebuild_index();
        }
        Some((self, answers))
    }

    /// Equal digests can hide different continuations, so matching also checks the full observation.
    fn matching_node(&self, board: u64, seen: &Observation) -> Option<usize> {
        self.nodes
            .iter()
            .position(|node| node.board == board && node.seen == *seen)
    }

    /// Decisions spent on what the tree holds, and on the comparisons it dropped that steps
    /// it holds still rest on.
    pub(super) fn spent(&self) -> u64 {
        self.nodes
            .iter()
            .flat_map(|node| &node.steps)
            .fold(self.owed(), |sum, step| sum.saturating_add(step.cost))
    }

    /// Decisions of the comparisons the tree dropped that steps it holds still rest on.
    fn owed(&self) -> u64 {
        let ties = self.nodes.iter().flat_map(|node| &node.steps);
        owed(ties.map(|step| step.tie), &self.taught)
    }

    /// Whether a line wins the game.
    fn won(&self) -> bool {
        self.lines.iter().any(|value| *value > MAX_BOARD_VALUE)
    }

    /// Whether `valued` is back on the board the search began from.
    fn returns(&self, valued: &Valued) -> bool {
        let board = valued.board.as_ref().map(|(board, _)| *board);
        board.is_some() && board == self.nodes.first().map(|root| root.board)
    }

    /// Forget the root's steps that `keep` does not hold. `true` when it held one.
    fn shed(&mut self, keep: impl Fn(&Step) -> bool) -> bool {
        let Some(root) = self.nodes.first_mut() else {
            return false;
        };
        let held = root.steps.len();
        root.steps.retain(keep);
        root.steps.len() != held
    }

    /// Forget the steps of the answer each node was at when the decisions ran out: they may
    /// have been cut short, and the node goes on from that answer.
    fn trim(&mut self) {
        for node in &mut self.nodes {
            let tried = node.tried;
            node.steps.retain(|step| step.index < tried);
        }
    }

    fn place(
        &mut self,
        from: usize,
        index: usize,
        valued: Valued,
        cost: u64,
        wide: bool,
        tie: Tie,
    ) {
        let Valued {
            outcome,
            value,
            board,
        } = valued;
        let Some((track, depth)) = self
            .nodes
            .get(from)
            .map(|node| (node.track, node.depth.saturating_add(1)))
        else {
            return;
        };
        let to = match (outcome.reached, board) {
            (Reached::Main, Some((board, seen))) => {
                Some(self.matching_node(board, &seen).unwrap_or_else(|| {
                    let position = self.nodes.len();
                    self.nodes.push(Node {
                        game: outcome.after,
                        board,
                        seen,
                        value,
                        track,
                        depth,
                        steps: Vec::new(),
                        tried: 0,
                    });
                    // A later node of the board waits: it is searched from once the tree
                    // holds no earlier one, as a search begun there would.
                    self.first_by_digest.entry(board).or_insert(position);
                    position
                }))
            }
            (Reached::Main | Reached::Passed | Reached::Finished(_), _) => None,
        };
        if let Some(line) = self.lines.get_mut(track)
            && value > *line
        {
            *line = value;
        }
        if let Some(node) = self.nodes.get_mut(from) {
            node.steps.push(Step {
                index,
                replies: outcome.replies,
                value,
                won: value > MAX_BOARD_VALUE,
                to,
                cost,
                wide,
                tie,
            });
        }
    }

    /// Forget the nodes no step leads to from the root.
    fn prune(&mut self) {
        let mut kept = vec![false; self.nodes.len()];
        let mut queue = vec![0_usize];
        if let Some(root) = kept.first_mut() {
            *root = true;
        }
        while let Some(position) = queue.pop() {
            let ends = self
                .nodes
                .get(position)
                .into_iter()
                .flat_map(|node| &node.steps)
                .filter_map(|step| step.to);
            for to in ends {
                if let Some(keep) = kept.get_mut(to)
                    && !*keep
                {
                    *keep = true;
                    queue.push(to);
                }
            }
        }
        if kept.iter().all(|keep| *keep) {
            return;
        }
        let mut next = 0_usize;
        let places: Vec<Option<usize>> = kept
            .iter()
            .map(|keep| {
                keep.then(|| {
                    let place = next;
                    next = next.saturating_add(1);
                    place
                })
            })
            .collect();
        self.nodes = mem::take(&mut self.nodes)
            .into_iter()
            .zip(&kept)
            .filter_map(|(node, keep)| keep.then_some(node))
            .collect();
        for step in self.nodes.iter_mut().flat_map(|node| &mut node.steps) {
            step.to = step.to.and_then(|to| places.get(to).copied().flatten());
        }
        self.rebuild_index();
    }

    fn rebuild_index(&mut self) {
        let mut first_by_digest = BTreeMap::new();
        for (position, node) in self.nodes.iter().enumerate() {
            first_by_digest.entry(node.board).or_insert(position);
        }
        self.first_by_digest = first_by_digest;
    }

    /// Approximate fresh-search priority so a kept line can be valued from the new root.
    fn retrack(&mut self, depth_cost: i64) {
        for node in &mut self.nodes {
            node.track = ASTRAY;
            node.depth = 0;
        }
        let firsts: Vec<(Option<usize>, i64)> = self
            .nodes
            .first()
            .into_iter()
            .flat_map(|root| &root.steps)
            .map(|step| (step.to, step.worth(1)))
            .collect();
        let mut lines = Vec::with_capacity(firsts.len());
        for (line, (to, value)) in firsts.into_iter().enumerate() {
            lines.push(value);
            self.claim(to, line, 1);
        }
        let mut done = vec![false; self.nodes.len()];
        loop {
            let next = self
                .nodes
                .iter()
                .enumerate()
                .skip(1)
                .filter(|(position, node)| {
                    node.track != ASTRAY
                        && !node.steps.is_empty()
                        && done.get(*position) == Some(&false)
                })
                .max_by_key(|(position, node)| {
                    (node.order(depth_cost), usize::MAX.saturating_sub(*position))
                })
                .map(|(position, _)| position);
            let Some((position, node)) =
                next.and_then(|position| Some((position, self.nodes.get(position)?)))
            else {
                break;
            };
            if let Some(mark) = done.get_mut(position) {
                *mark = true;
            }
            let (track, depth) = (node.track, node.depth.saturating_add(1));
            let ends: Vec<(Option<usize>, i64)> = node
                .steps
                .iter()
                // A step back to the root's board is no step of any line.
                .filter(|step| step.to != Some(0))
                .map(|step| (step.to, step.worth(depth)))
                .collect();
            for (to, value) in ends {
                if let Some(line) = lines.get_mut(track)
                    && value > *line
                {
                    *line = value;
                }
                self.claim(to, track, depth);
            }
        }
        self.lines = lines;
    }

    /// Put the node at `to` on the line `track`, `depth` actions from the root, unless a
    /// line reached it before.
    fn claim(&mut self, to: Option<usize>, track: usize, depth: u32) {
        if let Some(node) = to
            .filter(|to| *to != 0)
            .and_then(|to| self.nodes.get_mut(to))
            && node.track == ASTRAY
        {
            node.track = track;
            node.depth = depth;
        }
    }

    /// The best line found, unless ending the turn at once is worth as much. `completed` is
    /// a line found outside the tree.
    fn choose(&self, pass: Option<i64>, completed: Option<Line>) -> Option<Line> {
        // Ending the turn stays ahead of a line that gains nothing over it, and of two lines
        // worth the same the one listed first.
        let root = self.nodes.first()?;
        let mut floor = pass;
        let mut best = None;
        for (step, value) in root.steps.iter().zip(&self.lines) {
            if floor.is_none_or(|floor| *value > floor) {
                floor = Some(*value);
                best = Some(step);
            }
        }
        if let Some(line) = completed
            && floor.is_none_or(|floor| line.value > floor)
        {
            return Some(line);
        }
        best.zip(floor).map(|(step, value)| Line {
            index: step.index,
            replies: step.replies.clone(),
            value,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Tie, owed};

    #[test]
    fn a_dropped_comparison_is_owed_once_while_a_step_rests_on_it() {
        let taught = [7, 5, 3];
        // Two steps rest on the first comparison, which no step is a way of; the second is
        // still held; nothing rests on the third.
        let ties = [
            Tie::Rests(0),
            Tie::Free,
            Tie::Rests(0),
            Tie::Taught(1),
            Tie::Rests(1),
        ];
        assert_eq!(owed(ties.into_iter(), &taught), 7);
        assert_eq!(owed([Tie::Rests(1)].into_iter(), &taught), 5);
        assert_eq!(owed([Tie::Taught(0), Tie::Free].into_iter(), &taught), 0);
    }
}
