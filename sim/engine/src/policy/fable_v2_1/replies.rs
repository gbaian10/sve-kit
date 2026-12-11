//! Answers to the questions that are no main action.
//!
//! A supposed game can only be made where a main action is chosen. The answers a play then
//! asks for are tried on that game; this module says which are worth trying, the likeliest
//! first. Where nothing can be tried, the first of them is the answer given.

use super::board::{Board, cost_of};
use super::profile::{DECK_MARGIN, Weights};
use super::value::{UNQUOTED_COST, guarding, held, worth};
use crate::game::player::observation::{CardObservation, Observation};
use crate::game::player::{
    Answer, ClosingAnswer, ClosingQuestion, DecisionShape, EvolutionAnswer, EvolutionQuestion,
    IntegerSource, OpeningAnswer, OpeningQuestion, QuestionShape, SearchAnswer, SearchQuestion,
    SelectionMember, SelectionQuestion, Viewer,
};
use crate::policy::basic::reply;
use crate::policy::{Choice, candidates};

/// What a leader counts for among the things an effect may be aimed at.
const LEADER: i64 = 150;

fn listed(question: &QuestionShape, limit: usize) -> Vec<Choice> {
    candidates(question, limit).map_or_else(|_unlisted| Vec::new(), |found| found.choices)
}

/// The question-local coordinates a selection answer names.
fn named(choice: &Choice) -> &[u64] {
    match choice {
        Choice::Decision(
            Answer::Targets(handles)
            | Answer::TargetsWithRoles {
                targets: handles, ..
            }
            | Answer::CostMaterials(handles),
        )
        | Choice::Evolution(
            EvolutionAnswer::Materials(handles) | EvolutionAnswer::Discard(handles),
        ) => handles,
        Choice::Decision(_)
        | Choice::Evolution(_)
        | Choice::Opening(_)
        | Choice::Closing(_)
        | Choice::MainAction { .. } => &[],
    }
}

/// What the thing a selection offers is worth to whoever has it.
fn stake(
    seen: &Observation,
    board: &Board<'_>,
    member: &SelectionMember,
    weights: &Weights,
) -> i64 {
    if member.card.is_none() {
        return LEADER;
    }
    let Some(handle) = &member.object else {
        return weights.hand_card;
    };
    let unit = board
        .mine
        .unit(handle)
        .or_else(|| board.theirs.unit(handle));
    unit.map_or_else(
        || cost_of(seen, handle).map_or(weights.amulet, |cost| held(Some(cost), weights)),
        |unit| worth(unit, weights),
    )
}

/// The sum of `stake_of` over the members `choice` selects.
fn weigh(
    choice: &Choice,
    selection: &SelectionQuestion,
    stake_of: &impl Fn(&SelectionMember) -> i64,
) -> i64 {
    named(choice)
        .iter()
        .filter_map(|handle| {
            selection
                .members
                .iter()
                .find(|member| member.handle == *handle)
        })
        .fold(0_i64, |sum, member| sum.saturating_add(stake_of(member)))
}

/// Try a friendly target as well so a beneficial effect can win in search.
fn targets(
    viewer: Viewer,
    seen: &Observation,
    selection: &SelectionQuestion,
    mut listed: Vec<Choice>,
    weights: &Weights,
) -> Vec<Choice> {
    let board = Board::read(seen);
    let friendly = selection
        .members
        .iter()
        .all(|member| member.player == viewer);
    let harm = |member: &SelectionMember| {
        let stake = stake(seen, &board, member, weights);
        if member.player == viewer && !friendly {
            stake.saturating_neg()
        } else {
            stake
        }
    };
    listed.sort_by_cached_key(|choice| weigh(choice, selection, &harm).saturating_neg());
    let own = |choice: &Choice| {
        let picked = named(choice);
        !picked.is_empty()
            && picked.iter().all(|handle| {
                selection
                    .members
                    .iter()
                    .any(|member| member.handle == *handle && member.player == viewer)
            })
    };
    // Sorted by harm, the last answer that names only the seat's own cards is the best help
    // in a mixed selection and the smallest sacrifice in a friendly one.
    if let Some(position) = listed.iter().rposition(own)
        && position > 1
    {
        let other = listed.remove(position);
        listed.insert(1, other);
    }
    listed
}

/// Payments in kind: the smallest set that pays, made of what is worth least.
fn cheapest(
    seen: &Observation,
    selection: &SelectionQuestion,
    mut listed: Vec<Choice>,
    weights: &Weights,
) -> Vec<Choice> {
    let board = Board::read(seen);
    let stake_of = |member: &SelectionMember| stake(seen, &board, member, weights);
    listed.sort_by_cached_key(|choice| {
        let size = named(choice).len();
        (size == 0, size, weigh(choice, selection, &stake_of))
    });
    listed
}

/// Searches that find the most cards, one for each different set of printings.
fn searched(search: &SearchQuestion, mut listed: Vec<Choice>) -> Vec<Choice> {
    let printings = |choice: &Choice| {
        let handles: Vec<u64> = match choice {
            Choice::Decision(Answer::Search(SearchAnswer::Ungrouped(handles))) => handles.clone(),
            Choice::Decision(Answer::Search(SearchAnswer::Grouped(groups))) => {
                groups.iter().flatten().copied().collect()
            }
            Choice::Decision(_)
            | Choice::Evolution(_)
            | Choice::Opening(_)
            | Choice::Closing(_)
            | Choice::MainAction { .. } => Vec::new(),
        };
        let mut cards: Vec<&str> = handles
            .iter()
            .filter_map(|handle| search.cards.iter().find(|card| card.handle == *handle))
            .map(|card| card.card.as_str())
            .collect();
        cards.sort_unstable();
        cards
    };
    listed.sort_by_cached_key(|choice| usize::MAX.saturating_sub(printings(choice).len()));
    let mut found: Vec<Vec<&str>> = Vec::new();
    let mut kept = Vec::new();
    for choice in &listed {
        let cards = printings(choice);
        if !found.contains(&cards) {
            found.push(cards);
            kept.push(choice.clone());
        }
    }
    kept
}

/// Keep a hand that has a play for the second turn and another for the third.
fn mulligan(seen: &Observation, cards: &[CardObservation]) -> Vec<Choice> {
    let costs: Vec<i64> = cards
        .iter()
        .filter_map(|card| cost_of(seen, &card.handle))
        .collect();
    let within = |limit: i64| costs.iter().filter(|cost| **cost <= limit).count();
    let keep = Choice::Opening(OpeningAnswer::Keep);
    let again = Choice::Opening(OpeningAnswer::Mulligan(
        cards.iter().map(|card| card.handle.clone()).collect(),
    ));
    if costs.is_empty() || (within(2) >= 1 && within(3) >= 2) {
        vec![keep, again]
    } else {
        vec![again, keep]
    }
}

fn guard(seen: &Observation, cards: &[CardObservation], weights: &Weights) -> Vec<Choice> {
    let all = Choice::Closing(ClosingAnswer::GuardAct(
        cards.iter().map(|card| card.handle.clone()).collect(),
    ));
    let none = Choice::Closing(ClosingAnswer::GuardAct(Vec::new()));
    if guarding(&Board::read(seen), weights) {
        vec![all, none]
    } else {
        vec![none, all]
    }
}

/// Discard the cards quoted the least over the hand limit.
fn discard(seen: &Observation, cards: &[CardObservation], count: u64) -> Vec<Choice> {
    let mut order: Vec<&CardObservation> = cards.iter().collect();
    order.sort_by_cached_key(|card| cost_of(seen, &card.handle).unwrap_or(UNQUOTED_COST));
    let count = usize::try_from(count).unwrap_or(usize::MAX);
    if order.len() < count {
        return Vec::new();
    }
    vec![Choice::Closing(ClosingAnswer::Discard(
        order
            .iter()
            .take(count)
            .map(|card| card.handle.clone())
            .collect(),
    ))]
}

/// Super evolution before plain evolution, and play points before an evolution point.
fn payments(mut listed: Vec<Choice>) -> Vec<Choice> {
    listed.sort_by_key(|choice| match choice {
        Choice::Evolution(EvolutionAnswer::Payment {
            ep,
            super_evolution,
            ..
        }) => (!*super_evolution, *ep),
        Choice::Evolution(_)
        | Choice::Decision(_)
        | Choice::Opening(_)
        | Choice::Closing(_)
        | Choice::MainAction { .. } => (true, true),
    });
    listed
}

fn decision(
    viewer: Viewer,
    seen: Option<&Observation>,
    question: &QuestionShape,
    shape: &DecisionShape,
    weights: &Weights,
    limit: usize,
) -> Vec<Choice> {
    match shape {
        DecisionShape::Targets(selection) => seen.map_or_else(Vec::new, |seen| {
            targets(viewer, seen, selection, listed(question, limit), weights)
        }),
        DecisionShape::Discard {
            cards: selection, ..
        }
        | DecisionShape::CostMaterials(selection) => seen.map_or_else(Vec::new, |seen| {
            cheapest(seen, selection, listed(question, limit), weights)
        }),
        DecisionShape::Search(search) => searched(search, listed(question, limit)),
        DecisionShape::May
        | DecisionShape::OptionalCost
        | DecisionShape::ResolutionPayment
        | DecisionShape::WardEntry { .. }
        | DecisionShape::Modes { .. }
        | DecisionShape::ResolutionAlternative { .. }
        | DecisionShape::SearchReplacement(_) => listed(question, limit),
        DecisionShape::BeforeDraw => {
            let mut answers = listed(question, limit);
            // Drawing on comes first unless the deck is about to run out.
            let thin = seen.is_some_and(|seen| Board::read(seen).mine.deck <= DECK_MARGIN);
            if !thin {
                answers.reverse();
            }
            answers
        }
        DecisionShape::Integer {
            source: IntegerSource::XCost,
            ..
        } => {
            // The largest X that can be paid, then the smallest.
            let mut answers = listed(question, limit);
            if let Some(largest) = answers.pop() {
                answers.insert(0, largest);
            }
            answers.truncate(2);
            answers
        }
        DecisionShape::Integer {
            source: IntegerSource::NumberDeclaration | IntegerSource::Other,
            ..
        }
        | DecisionShape::DiceReroll { .. }
        | DecisionShape::Abilities(_)
        | DecisionShape::ResourceEntryPayment { .. }
        | DecisionShape::Quick { .. }
        | DecisionShape::ExchangeRoutes(_)
        | DecisionShape::Pending(_)
        | DecisionShape::TriggerQuota(_)
        | DecisionShape::DeclareName(_)
        | DecisionShape::Order(_)
        | DecisionShape::DamageReplacements(_)
        | DecisionShape::DriveTrigger { .. }
        | DecisionShape::SearchPartition(_)
        | DecisionShape::MovementCapacity(_)
        | DecisionShape::Distribution(_)
        | DecisionShape::TokenCapacity(_) => Vec::new(),
    }
}

/// The one answer `question` admits, when ranking it would only read the board to return
/// that answer.
pub(super) fn only(question: &QuestionShape, limit: usize) -> Option<Choice> {
    if !matches!(
        question,
        QuestionShape::Decision(
            DecisionShape::Targets(_)
                | DecisionShape::Discard { .. }
                | DecisionShape::CostMaterials(_)
                | DecisionShape::BeforeDraw
        )
    ) {
        return None;
    }
    // Two answers are enough to know there is more than one.
    let mut answers = listed(question, limit.min(2));
    if answers.len() == 1 {
        answers.pop()
    } else {
        None
    }
}

/// Whether ranking the answers to `question` reads the board.
pub(super) const fn reads_board(question: &QuestionShape) -> bool {
    matches!(
        question,
        QuestionShape::Opening(OpeningQuestion::Mulligan(_))
            | QuestionShape::Closing(_)
            | QuestionShape::Decision(
                DecisionShape::Targets(_)
                    | DecisionShape::Discard { .. }
                    | DecisionShape::CostMaterials(_)
                    | DecisionShape::BeforeDraw
            )
    )
}

/// Use the default policy for questions without a dedicated ranking.
pub(super) fn ranked(
    viewer: Viewer,
    seen: Option<&Observation>,
    question: &QuestionShape,
    weights: &Weights,
    limit: usize,
    breadth: usize,
) -> Vec<Choice> {
    let mut ranked = match question {
        QuestionShape::Opening(OpeningQuestion::Mulligan(cards)) => {
            seen.map_or_else(Vec::new, |seen| mulligan(seen, cards))
        }
        QuestionShape::Closing(ClosingQuestion::GuardAct(cards)) => {
            seen.map_or_else(Vec::new, |seen| guard(seen, cards, weights))
        }
        QuestionShape::Closing(ClosingQuestion::Discard { cards, count }) => {
            seen.map_or_else(Vec::new, |seen| discard(seen, cards, *count))
        }
        QuestionShape::Evolution(EvolutionQuestion::Payment(_)) => {
            payments(listed(question, limit))
        }
        QuestionShape::Evolution(EvolutionQuestion::Form(_)) => listed(question, limit),
        QuestionShape::Decision(shape) => decision(viewer, seen, question, shape, weights, limit),
        QuestionShape::Evolution(
            EvolutionQuestion::Materials(_) | EvolutionQuestion::Discard(_),
        )
        | QuestionShape::Opening(OpeningQuestion::StartAmulet(_) | OpeningQuestion::FirstPlayer)
        | QuestionShape::ActionWindow(_) => Vec::new(),
    };
    ranked.truncate(breadth.max(1).min(limit));
    if ranked.is_empty()
        && let Ok(Some(choice)) = reply(viewer, question)
    {
        ranked.push(choice);
    }
    ranked
}
