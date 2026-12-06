//! The answers one question admits, in an order every strategy and search shares.

use super::decision::{count, ordered};
use super::selection::{searches, selections};
use super::{Choice, PolicyFailure, SelectionAnswer, distribute};
use crate::game::player::{
    Answer, CardOption, ClosingAnswer, ClosingQuestion, DecisionShape, DiscardKind,
    EvolutionAnswer, EvolutionPayment, EvolutionQuestion, MainActionAnswer, MainActions,
    MainIntentKind, OpeningAnswer, OpeningQuestion, PartitionQuestion, QuestionShape,
    SelectionQuestion, Viewer,
};
use crate::ir::{Cardinality, ModeId, Nat, SearchReplacementAnswer, StepwiseAnswer, TriggerIcon};

/// The answers a seat may give to one question.
///
/// Every answer lies in the domain the question states; the rules still check the one that is
/// submitted, as they check any answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidates {
    /// Answers in a stable order: options as the question lists them, sets of cards by size
    /// and then by position.
    pub choices: Vec<Choice>,
    /// Whether answers were left out: the limit cut the list, or the question has answers
    /// that are not listed one by one, such as every order or every way to share an amount.
    pub partial: bool,
}

struct Listing {
    choices: Vec<Choice>,
    partial: bool,
    limit: usize,
}

impl Listing {
    const fn left(&self) -> usize {
        self.limit.saturating_sub(self.choices.len())
    }

    fn push(&mut self, choice: Choice) {
        if self.left() == 0 {
            self.partial = true;
        } else {
            self.choices.push(choice);
        }
    }

    fn extend(&mut self, choices: impl IntoIterator<Item = Choice>) {
        for choice in choices.into_iter().take(self.left().saturating_add(1)) {
            self.push(choice);
        }
    }

    fn answers(&mut self, answers: impl IntoIterator<Item = Answer>) {
        self.extend(answers.into_iter().map(Choice::Decision));
    }

    /// One more than fits is asked for, so a cut list is known to be cut.
    fn selections(
        &mut self,
        question: &SelectionQuestion,
        wrap: impl Fn(SelectionAnswer) -> Choice,
    ) -> Result<(), PolicyFailure> {
        let (found, cut) = selections(question, self.left().saturating_add(1))?;
        self.extend(found.into_iter().map(wrap));
        self.partial |= cut;
        Ok(())
    }

    /// Selections that carry no roles: materials, discards and payments.
    fn materials(
        &mut self,
        question: &SelectionQuestion,
        wrap: impl Fn(Vec<u64>) -> Choice,
    ) -> Result<(), PolicyFailure> {
        if !question.roles.is_empty() {
            return Err(PolicyFailure::InvalidQuestion);
        }
        self.selections(question, |answer| wrap(answer.targets))
    }

    fn sets(&mut self, sets: &[Vec<usize>], wrap: impl Fn(&[usize]) -> Option<Choice>) {
        self.extend(sets.iter().filter_map(|set| wrap(set)));
    }
}

/// Sets of `size` positions out of `len`, in position order, until `out` holds `limit`.
fn combinations(len: usize, size: usize, limit: usize, out: &mut Vec<Vec<usize>>) {
    let mut selected = Vec::with_capacity(size);
    let mut cursor = 0_usize;
    loop {
        if out.len() >= limit {
            return;
        }
        let missing = size.saturating_sub(selected.len());
        if missing == 0 {
            out.push(selected.clone());
        }
        if missing > 0 && len.saturating_sub(cursor) >= missing {
            selected.push(cursor);
            cursor = cursor.saturating_add(1);
            continue;
        }
        let Some(previous) = selected.pop() else {
            return;
        };
        cursor = previous.saturating_add(1);
    }
}

/// Sets of `minimum..=maximum` positions out of `len`: smaller sets first.
fn subsets(len: usize, minimum: usize, maximum: usize, limit: usize) -> Vec<Vec<usize>> {
    let mut out = Vec::new();
    for size in minimum..=maximum.min(len) {
        if out.len() >= limit {
            break;
        }
        combinations(len, size, limit, &mut out);
    }
    out
}

/// Every order of `len` positions, the given order first, until `limit`.
fn orders(len: usize, limit: usize) -> Vec<Vec<usize>> {
    let mut out = Vec::new();
    let mut selected = Vec::with_capacity(len);
    let mut cursor = 0_usize;
    loop {
        if out.len() >= limit {
            return out;
        }
        if selected.len() == len {
            out.push(selected.clone());
        }
        // A complete order has no position left to take.
        if let Some(next) = (cursor..len).find(|index| !selected.contains(index)) {
            selected.push(next);
            cursor = 0;
            continue;
        }
        let Some(previous) = selected.pop() else {
            return out;
        };
        cursor = previous.saturating_add(1);
    }
}

fn picked<T>(items: &[T], positions: &[usize]) -> Option<Vec<T>>
where
    T: Clone,
{
    positions
        .iter()
        .map(|position| items.get(*position).cloned())
        .collect()
}

fn bounds(cardinality: Cardinality, available: usize) -> (usize, usize) {
    let minimum = usize::try_from(cardinality.minimum.0).unwrap_or(usize::MAX);
    let maximum = cardinality.maximum.map_or(available, |maximum| {
        usize::try_from(maximum.0).unwrap_or(usize::MAX)
    });
    (minimum, maximum.min(available))
}

fn main_actions(listing: &mut Listing, actions: &MainActions) {
    for intent in &actions.intents {
        if listing.partial {
            break;
        }
        if let MainIntentKind::Attack { targets, .. } = &intent.kind {
            listing.extend(targets.iter().map(|target| Choice::MainAction {
                intent: intent.clone(),
                answer: MainActionAnswer::Attack(target.clone()),
            }));
        } else {
            listing.push(Choice::MainAction {
                intent: intent.clone(),
                answer: MainActionAnswer::None,
            });
        }
    }
}

fn opening(listing: &mut Listing, question: &OpeningQuestion) {
    match question {
        OpeningQuestion::StartAmulet(cards) => listing.extend(
            cards
                .iter()
                .map(|card| Choice::Opening(OpeningAnswer::StartAmulet(card.handle.clone()))),
        ),
        OpeningQuestion::FirstPlayer => listing.extend(
            [Viewer::P1, Viewer::P2]
                .map(|first| Choice::Opening(OpeningAnswer::FirstPlayer(first))),
        ),
        OpeningQuestion::Mulligan(cards) => {
            listing.push(Choice::Opening(OpeningAnswer::Keep));
            listing.push(Choice::Opening(OpeningAnswer::Mulligan(
                cards.iter().map(|card| card.handle.clone()).collect(),
            )));
            // The other bottom orders return the same cards.
            listing.partial |= cards.len() > 1;
        }
    }
}

fn payments(listing: &mut Listing, payment: EvolutionPayment) {
    for (ep, super_evolution) in [(false, true), (false, false), (true, true), (true, false)] {
        let Some(pp) = payment.total_pp.checked_sub(i64::from(ep)) else {
            continue;
        };
        if payment.is_valid(pp, ep, super_evolution) {
            listing.push(Choice::Evolution(EvolutionAnswer::Payment {
                pp,
                ep,
                super_evolution,
            }));
        }
    }
}

fn evolution(listing: &mut Listing, question: &EvolutionQuestion) -> Result<(), PolicyFailure> {
    match question {
        EvolutionQuestion::Form(forms) => listing.extend(
            forms
                .iter()
                .map(|form| Choice::Evolution(EvolutionAnswer::Form(form.id))),
        ),
        EvolutionQuestion::Materials(question) => listing.materials(question, |handles| {
            Choice::Evolution(EvolutionAnswer::Materials(handles))
        })?,
        EvolutionQuestion::Discard(question) => listing.materials(question, |handles| {
            Choice::Evolution(EvolutionAnswer::Discard(handles))
        })?,
        EvolutionQuestion::Payment(payment) => payments(listing, *payment),
    }
    Ok(())
}

fn closing(listing: &mut Listing, question: &ClosingQuestion) {
    let ask = listing.left().saturating_add(1);
    match question {
        ClosingQuestion::GuardAct(cards) => {
            let handles: Vec<_> = cards.iter().map(|card| card.handle.clone()).collect();
            listing.sets(&subsets(handles.len(), 0, handles.len(), ask), |set| {
                picked(&handles, set).map(|chosen| Choice::Closing(ClosingAnswer::GuardAct(chosen)))
            });
        }
        ClosingQuestion::Discard { cards, count } => {
            let handles: Vec<_> = cards.iter().map(|card| card.handle.clone()).collect();
            let size = usize::try_from(*count).unwrap_or(usize::MAX);
            listing.sets(&subsets(handles.len(), size, size, ask), |set| {
                picked(&handles, set).map(|chosen| Choice::Closing(ClosingAnswer::Discard(chosen)))
            });
        }
    }
}

fn partitions(listing: &mut Listing, question: &PartitionQuestion) -> Result<(), PolicyFailure> {
    let handles = ordered(question.cards.iter().map(|card| card.handle))?;
    // The same validation as the default answer, whose size is the smallest one listed.
    let smallest = count(question.cardinality, handles.len())?;
    let (minimum, maximum) = bounds(question.cardinality, handles.len());
    let ask = listing.left().saturating_add(1);
    listing.sets(&subsets(handles.len(), smallest, maximum, ask), |set| {
        picked(&handles, set).map(|chosen| Choice::Decision(Answer::SearchPartition(chosen)))
    });
    // Choosing no card comes last, as the default answer prefers a card.
    if minimum < smallest {
        listing.push(Choice::Decision(Answer::SearchPartition(Vec::new())));
    }
    Ok(())
}

fn orderings(listing: &mut Listing, handles: &[u64]) {
    let ask = listing.left().saturating_add(1);
    listing.sets(&orders(handles.len(), ask), |order| {
        picked(handles, order).map(|chosen| Choice::Decision(Answer::Order(chosen)))
    });
}

fn modes(
    listing: &mut Listing,
    ids: &[ModeId],
    cardinality: Cardinality,
    limit: Nat,
) -> Result<(), PolicyFailure> {
    drop(ordered(ids.iter().map(|id| id.0))?);
    let cap = usize::try_from(limit.0)
        .unwrap_or(usize::MAX)
        .min(ids.len());
    // Native zero availability skips the printed minimum, rather than inventing an option.
    if cap == 0 {
        listing.push(Choice::Decision(Answer::Modes(Vec::new())));
        return Ok(());
    }
    if cardinality.minimum == Nat(0) && cap != ids.len() {
        return Err(PolicyFailure::NoSolution);
    }
    let size = count(cardinality, cap)?;
    let (minimum, maximum) = bounds(cardinality, cap);
    // Only the size the default answer uses is listed; other legal sizes are left out.
    listing.partial |= minimum < size || maximum > size;
    let ask = listing.left().saturating_add(1);
    listing.sets(&subsets(ids.len(), size, size, ask), |set| {
        picked(ids, set).map(|chosen| Choice::Decision(Answer::Modes(chosen)))
    });
    Ok(())
}

fn drive_trigger(listing: &mut Listing, icon: TriggerIcon, targets: &[CardOption]) {
    match icon {
        TriggerIcon::Critical | TriggerIcon::Stand if !targets.is_empty() => {
            listing.answers(targets.iter().map(|card| Answer::DriveTrigger {
                accept: true,
                target: Some(card.handle),
            }));
        }
        TriggerIcon::Critical | TriggerIcon::Stand | TriggerIcon::Draw | TriggerIcon::Heal => {
            listing.answers([Answer::DriveTrigger {
                accept: true,
                target: None,
            }]);
        }
        TriggerIcon::Front => {}
    }
    listing.answers([Answer::DriveTrigger {
        accept: false,
        target: None,
    }]);
}

#[expect(
    clippy::too_many_lines,
    reason = "Exhaustive public decision mapping keeps every native answer channel visible."
)]
fn decision(listing: &mut Listing, question: &DecisionShape) -> Result<(), PolicyFailure> {
    match question {
        DecisionShape::DiceReroll { remaining, .. } => {
            listing.answers([Answer::Integer(Nat(0))]);
            if remaining.0 > 0 {
                listing.answers([Answer::Integer(Nat(1))]);
            }
        }
        DecisionShape::Abilities(options) => {
            listing.answers(options.iter().map(|option| Answer::Ability(option.handle)));
        }
        DecisionShape::ResourceEntryPayment {
            materials,
            ep_allowed,
        } => {
            // With the EP first, as the default answer pays.
            for use_ep in [true, false] {
                if use_ep && !*ep_allowed {
                    continue;
                }
                listing.materials(materials, |handles| {
                    Choice::Decision(Answer::ResourceEntryPayment {
                        materials: handles,
                        use_ep,
                    })
                })?;
            }
        }
        DecisionShape::WardEntry { .. } => {
            listing.answers([Answer::WardEntry(true), Answer::WardEntry(false)]);
        }
        DecisionShape::Quick { options, .. } => {
            listing.answers([Answer::Quick(None)]);
            listing.answers(
                options
                    .iter()
                    .map(|option| Answer::Quick(Some(option.handle))),
            );
        }
        DecisionShape::OptionalCost | DecisionShape::ResolutionPayment => {
            listing.answers([Answer::OptionalCost(true), Answer::OptionalCost(false)]);
        }
        DecisionShape::May => {
            listing.answers([Answer::Integer(Nat(1)), Answer::Integer(Nat(0))]);
        }
        DecisionShape::BeforeDraw => listing.answers([
            Answer::Stepwise(StepwiseAnswer::Stop),
            Answer::Stepwise(StepwiseAnswer::Continue),
        ]),
        DecisionShape::CostMaterials(question)
        | DecisionShape::Discard {
            kind: DiscardKind::Cost,
            cards: question,
        } => listing.materials(question, |handles| {
            Choice::Decision(Answer::CostMaterials(handles))
        })?,
        DecisionShape::Discard {
            kind: DiscardKind::Effect,
            cards,
        } => listing.materials(cards, |handles| Choice::Decision(Answer::Targets(handles)))?,
        DecisionShape::ExchangeRoutes(routes) => {
            listing.answers(routes.iter().map(|route| Answer::Integer(route.index)));
        }
        DecisionShape::Pending(options) => {
            listing.answers(options.iter().map(|option| Answer::Pending(option.handle)));
        }
        DecisionShape::TriggerQuota(quota) => listing.answers(
            quota
                .candidates
                .iter()
                .map(|candidate| Answer::TriggerQuota(candidate.handle)),
        ),
        DecisionShape::Integer { bounds, .. } => {
            let Some(maximum) = bounds.maximum else {
                listing.answers([Answer::Integer(bounds.minimum)]);
                listing.partial |= bounds.minimum.0 < u64::MAX;
                return Ok(());
            };
            if maximum.0 < bounds.minimum.0 {
                return Err(PolicyFailure::InvalidQuestion);
            }
            listing
                .answers((bounds.minimum.0..=maximum.0).map(|value| Answer::Integer(Nat(value))));
        }
        DecisionShape::DeclareName(names) => {
            listing.answers(names.iter().cloned().map(Answer::DeclareName));
        }
        DecisionShape::Order(cards) => {
            orderings(
                listing,
                &ordered(cards.cards.iter().map(|card| card.handle))?,
            );
        }
        DecisionShape::DamageReplacements(options) => {
            orderings(
                listing,
                &ordered(options.iter().map(|option| option.handle))?,
            );
        }
        DecisionShape::DriveTrigger { icon, targets } => drive_trigger(listing, *icon, targets),
        DecisionShape::Search(question) => {
            let (found, cut) = searches(question, listing.left().saturating_add(1))?;
            listing.answers(found.into_iter().map(Answer::Search));
            listing.partial |= cut;
        }
        DecisionShape::SearchPartition(question) => partitions(listing, &question.selection)?,
        DecisionShape::MovementCapacity(question) => partitions(listing, &question.selection)?,
        DecisionShape::Distribution(question) => {
            let shares = distribute(question)?;
            listing.partial |= shares.len() > 1
                && shares
                    .first()
                    .is_some_and(|share| share.amount.0 > question.minimum.0);
            listing.answers([Answer::Distribution(shares)]);
        }
        DecisionShape::SearchReplacement(_) => listing.answers([
            Answer::SearchReplacement(SearchReplacementAnswer::Original),
            Answer::SearchReplacement(SearchReplacementAnswer::Replacement),
        ]),
        DecisionShape::Targets(question) => {
            let roles = !question.roles.is_empty();
            listing.selections(question, |answer| {
                Choice::Decision(if roles {
                    Answer::TargetsWithRoles {
                        targets: answer.targets,
                        roles: answer.roles,
                    }
                } else {
                    Answer::Targets(answer.targets)
                })
            })?;
        }
        DecisionShape::TokenCapacity(question) => listing.answers(
            (0..question.choices.len())
                .filter_map(|index| u64::try_from(index).ok())
                .map(Answer::TokenCapacity),
        ),
        DecisionShape::Modes {
            modes: ids,
            cardinality,
            count,
        }
        | DecisionShape::ResolutionAlternative {
            modes: ids,
            cardinality,
            count,
        } => modes(listing, ids, *cardinality, *count)?,
    }
    Ok(())
}

/// List the answers `question` admits, at most `limit`, in an order that depends on the
/// question alone.
///
/// # Errors
/// Returns malformed-question or search-budget errors, as the default answers do.
pub fn candidates(question: &QuestionShape, limit: usize) -> Result<Candidates, PolicyFailure> {
    let mut listing = Listing {
        choices: Vec::new(),
        partial: false,
        limit,
    };
    match question {
        QuestionShape::ActionWindow(actions) => main_actions(&mut listing, actions),
        QuestionShape::Opening(question) => opening(&mut listing, question),
        QuestionShape::Evolution(question) => evolution(&mut listing, question)?,
        QuestionShape::Closing(question) => closing(&mut listing, question),
        QuestionShape::Decision(question) => decision(&mut listing, question)?,
    }
    Ok(Candidates {
        choices: listing.choices,
        partial: listing.partial,
    })
}
