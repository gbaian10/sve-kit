//! Search retains its private candidate policy over the shared property-only condition core.

use crate::game::effects::RevealAccess;
use crate::game::internal::player::CandidateLinks;
use crate::game::player::PartitionQuestion;
use crate::game::player::Viewer;
use crate::game::player::observation::{ObservedZone, viewer};
use crate::game::player::{
    SearchFacts, SearchPartitionFacts, SearchPartitionQuestion, SearchQuestion,
    SelectionDestination, SelectionGroup,
};

use super::card::selection::constraints::{
    DistinctProperties, PropertyKey, check_count, within_original_cost_cap,
};
use super::movement::FieldArrival;
use super::{
    Execution, Fact, Game, InputDomain, InstructionOutcome, OrderCard, Result, Wait, contains,
    invalid, seat_name, unsupported,
};
use crate::ir::observation_selection::{CardTotals, card_totals};
use crate::ir::public_numbers;
use crate::ir::trigger_restrictions::suppresses_fanfare;
use crate::ir::{
    AbilityOrigin, Action, AggregateBound, Binding, Bool, Cardinality, CharacteristicView,
    Comparison, DecisionId, Expr, Instruction, Int, KeywordId, MoveDestination, MoveMethod,
    MoveResult, MoveSpec, Nat, NumericProperty, ObjectOperand, ObjectProperty, ObjectRef,
    ObjectView, OwnerZone, PlayerId, PlayerRelation, Posture, Predicate, Requirement, Requirements,
    RuntimeObjectView, RuntimeZoneRef, SearchDestination, SearchOutcome, SearchPartition,
    SearchPartitionAnswer, SearchSelectionAnswer, SelectionView, Selector, SnapshotId, ZoneKind,
    ZoneRef,
};
use alloc::collections::{BTreeSet, VecDeque};
use serde_json::{Value, json};

mod keywords;
pub(in crate::game::internal) use keywords::{has_earth_rite_cost, has_keyword};
mod replacement;
pub(super) use replacement::ReplacementWait;

/// Frozen selection constraints visible only to the authenticated searcher.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchDomain {
    /// Printed faces with handles scoped to this question's token.
    pub cards: Vec<OrderCard>,
    /// Effective total bounds, including the conditional-search exception.
    pub cardinality: Cardinality,
    /// Printed groups, all answered together; empty groups remain present.
    pub groups: Option<Vec<SearchGroup>>,
}

/// One group's intersection with the global filter, without physical identities.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchGroup {
    /// Handles from the same `SearchDomain`.
    pub handles: Vec<u64>,
    /// Effective bounds for this group.
    pub cardinality: Cardinality,
}

/// Wire-facing selection shape; the authority converts handles to typed old generations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SearchAnswer {
    /// No grouping constraint.
    Ungrouped(Vec<u64>),
    /// Every printed group, including empty entries.
    Grouped(Vec<Vec<u64>>),
}

/// Frozen candidates for a searched destination or a movement capacity allocation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchPartitionDomain {
    /// Fresh handles scoped to this allocation question.
    pub cards: Vec<OrderCard>,
    /// Printed bounds truncated to the number of remaining found members.
    pub cardinality: Cardinality,
}

#[derive(Clone, Debug)]
pub(super) struct SearchArrival {
    player: PlayerId,
    members: Vec<ObjectRef>,
    to: MoveDestination,
    field: FieldArrival,
    next: AfterArrival,
}

#[derive(Clone, Debug)]
enum AfterArrival {
    Finish {
        instruction: Box<Instruction>,
        outcome: SearchOutcome,
    },
    Partition(PartitionContinuation),
}

#[derive(Clone, Debug)]
struct PartitionContinuation {
    links: CandidateLinks,
    instruction: Box<Instruction>,
    player: PlayerId,
    outcome: SearchOutcome,
    remaining: Vec<ObjectRef>,
    destinations: VecDeque<SearchPartition>,
    next_handle: u64,
    capacity_remainder: Option<MoveDestination>,
    arrival: FieldArrival,
}

/// A search selects a set. Its frozen domain determines movement and subsequent partition order.
fn in_search_order(domain: &[ObjectRef], selected: &[ObjectRef]) -> Vec<ObjectRef> {
    domain
        .iter()
        .copied()
        .filter(|object| selected.contains(object))
        .collect()
}

#[derive(Clone, Debug)]
pub(super) struct PartitionWait {
    continuation: PartitionContinuation,
    partition: SearchPartition,
    domain: SearchPartitionDomain,
    deck: Vec<String>,
    snapshot: SnapshotId,
    facts: SearchPartitionFacts,
}

#[derive(Clone, Debug)]
pub(super) struct SearchWait {
    links: CandidateLinks,
    instruction: Box<Instruction>,
    player: PlayerId,
    deck: Vec<String>,
    members: Vec<ObjectRef>,
    group_members: Option<Vec<Vec<ObjectRef>>>,
    domain: SearchDomain,
    facts: SearchFacts,
    snapshot: SnapshotId,
    conditional: bool,
    distinct_names: bool,
    names: Vec<Vec<String>>,
    /// 元のコストの合計がN以下 over every found card.
    cost_cap: Option<i64>,
}

pub(super) fn packet(domain: &SearchDomain) -> Value {
    json!({"kind":"search","cards":domain.cards.iter().map(|card| json!({"handle":card.handle,"card":card.card,"name":card.name})).collect::<Vec<_>>(),
        "minimum":domain.cardinality.minimum.0,"maximum":domain.cardinality.maximum.map(|n| n.0),
        "groups":domain.groups.as_ref().map(|groups| groups.iter().map(|group| json!({"handles":group.handles,"minimum":group.cardinality.minimum.0,"maximum":group.cardinality.maximum.map(|n| n.0)})).collect::<Vec<_>>())})
}

pub(super) fn check_predicate(value: &Expr<Bool>, candidate: Binding<ObjectRef>) -> Result<bool> {
    super::conditions::ConditionPlan::compile(value, candidate, super::conditions::Policy::Search)
        .map(|plan| plan.conditional())
}

fn candidate_view(view: &ObjectView, candidate: Binding<ObjectRef>) -> bool {
    matches!(view, ObjectView::Current { object } if matches!(object.as_ref(), ObjectOperand::Bound { binding } if *binding == candidate))
}

pub(super) fn check_action(action: &Action) -> Result<()> {
    let Action::Search {
        player,
        candidate,
        filter,
        groups,
        destination,
        cardinality,
        continuation,
        ..
    } = action
    else {
        return Ok(());
    };
    let conditional = check_predicate(filter, *candidate)?
        || groups
            .as_ref()
            .is_some_and(|g| g.distinct_by == Some(ObjectProperty::Names));
    if let Some(groups) = groups {
        if matches!(
            search_bounds(&groups.aggregate_bounds)?.0,
            CardTotals::Unsupported
        ) || !matches!(groups.distinct_by, None | Some(ObjectProperty::Names))
        {
            return Err(unsupported("search aggregates or distinct property"));
        }
        for group in &groups.groups {
            let Selector::Zone {
                players,
                zone: ZoneKind::Deck,
                view: SelectionView::Current {},
                binding,
                predicate,
            } = &group.selector
            else {
                return Err(unsupported("search group selector"));
            };
            if players.relative_to != *player
                || players.relation != PlayerRelation::SelfPlayer
                || !contains(players.cardinality, Nat(1))
                || (!check_predicate(predicate, *binding)? && !conditional)
            {
                return Err(unsupported("search group classification or owner"));
            }
        }
    }
    let movement = match destination {
        Some(SearchDestination::Single { movement }) => movement,
        Some(SearchDestination::OptionalSelfReplacement {
            predicate,
            movement,
            ..
        }) if cardinality.maximum.is_some_and(|maximum| maximum.0 <= 1)
            && matches!(
                &movement.to,
                MoveDestination::Shared {
                    zone: ZoneRef {
                        kind: ZoneKind::Field,
                        ..
                    }
                }
            ) =>
        {
            replacement::check_predicate(predicate, continuation.found)?;
            movement
        }
        Some(SearchDestination::Partition { destinations }) => {
            for partition in destinations {
                check_destination(&partition.zone)?;
            }
            return Ok(());
        }
        _ => return Err(unsupported("search destination or incomplete allocation")),
    };
    check_movement(movement)?;
    if movement.initial_posture.is_some()
        && (!matches!(destination, Some(SearchDestination::Single { .. }))
            || groups.is_some()
            || cardinality.maximum != Some(Nat(1)))
    {
        return Err(unsupported("single ungrouped acted search"));
    }
    // Whether a found spell stays in the deck is unadmitted; a count-only search could be forced to pick one.
    if !conditional
        && groups.is_none()
        && matches!(
            &movement.to,
            MoveDestination::Shared {
                zone: ZoneRef {
                    kind: ZoneKind::Field,
                    ..
                }
            }
        )
    {
        return Err(unsupported("count-only search onto the field"));
    }
    Ok(())
}

fn search_bounds(bounds: &[AggregateBound]) -> Result<(CardTotals, Option<&Expr<Int>>)> {
    if let Some((last, rest)) = bounds.split_last()
        && last.property == NumericProperty::Count
    {
        if last.comparison != Comparison::LessEqual || !public_numbers::check(&last.value) {
            return Err(unsupported("search count cap"));
        }
        return Ok((card_totals(rest), Some(&last.value)));
    }
    Ok((card_totals(bounds), None))
}

fn check_movement(movement: &MoveSpec) -> Result<()> {
    let posture_allowed = movement.initial_posture.is_none()
        || matches!(
            (movement.initial_posture, &movement.to),
            (
                Some(Posture::Acted),
                MoveDestination::Shared {
                    zone: ZoneRef {
                        kind: ZoneKind::Field,
                        ..
                    }
                }
            )
        );
    if movement.position.is_some()
        || movement.order.is_some()
        || !posture_allowed
        || !(movement.entry_effects.is_empty()
            || (suppresses_fanfare(&movement.entry_effects)
                && matches!(&movement.to, MoveDestination::Shared {zone} if zone.kind == ZoneKind::Field)))
    {
        return Err(unsupported("search movement"));
    }
    check_destination(&movement.to)
}

fn check_destination(destination: &MoveDestination) -> Result<()> {
    if !matches!(
        destination,
        MoveDestination::Owners {
            zone: OwnerZone::Hand | OwnerZone::Cemetery | OwnerZone::Banish
        } | MoveDestination::Shared {
            zone: ZoneRef {
                kind: ZoneKind::Ex | ZoneKind::Field,
                ..
            }
        }
    ) {
        return Err(unsupported("search movement"));
    }
    Ok(())
}

/// These capabilities still require an authorized selector spine at their use site.
pub(super) fn private_requirement(code: &str) -> bool {
    matches!(
        code,
        "shape.Action.Search"
            | "action.search"
            | "shape.SearchDestination.Single"
            | "shape.SearchDestination.Partition"
            | "shape.SearchDestination.OptionalSelfReplacement"
            | "shape.Predicate.SearchFoundAny"
            | "shape.Predicate.NameContains"
            | "predicate.name-contains"
            | "shape.Predicate.NamesIntersect"
            | "predicate.names-intersect"
            | "shape.NamesRead.Names"
            | "read.name"
            | "shape.ObjectOperand.Bound"
            | "shape.Predicate.HasAbility"
            | "predicate.has-ability"
            | "shape.AbilitiesRead.Abilities"
            | "read.abilities"
            | "shape.Predicate.HasTrait"
            | "predicate.has-trait"
            | "shape.TraitsRead.Traits"
            | "read.traits"
            | "shape.Predicate.KindEquals"
            | "predicate.kind-equals"
            | "shape.Predicate.ClassEquals"
            | "predicate.class-equals"
            | "shape.ClassRead.Class"
            | "read.affiliation.class"
            | "shape.Info.Present"
            | "shape.BoolRead.State"
            | "read.state"
            | "internal.BooleanState.TokenStatus"
            | "shape.KindRead.Kind"
            | "read.kind"
            | "shape.Predicate.PostureEquals"
            | "predicate.posture-equals"
            | "shape.PostureRead.Posture"
            | "read.state.posture"
            | "internal.CharacteristicView.Original"
            | "internal.KeywordId.Evolution"
            | "internal.CardKind.Follower"
            | "internal.CardKind.Spell"
            | "internal.CardKind.Amulet"
            | "shape.MoveDestination.Shared"
            | "internal.OwnerZone.Hand"
            | "internal.Disjointness.Disjoint"
            | "internal.ObjectProperty.Names"
    )
}

// Grants and characteristic predicates share identifiers, but their checked owners differ.
pub(super) fn keyword_requirement(
    requirements: &Requirements,
    requirement: &Requirement,
    origins: &BTreeSet<String>,
) -> bool {
    if !matches!(
        requirement.capability.code,
        "internal.KeywordId.Ward"
            | "internal.KeywordId.Aura"
            | "internal.KeywordId.Storm"
            | "internal.KeywordId.Rush"
            | "internal.KeywordId.Bane"
            | "internal.KeywordId.Intimidate"
            | "internal.KeywordId.Assail"
            | "internal.KeywordId.Stack"
            | "internal.KeywordId.EarthRite"
            | "internal.KeywordId.Lastword"
            | "internal.KeywordId.QuickActivation"
            | "internal.KeywordId.QuickSpell"
    ) {
        return false;
    }
    requirement.locations.iter().all(|location| {
        origins.contains(&location.ir_path)
            || requirements
                .required
                .iter()
                .filter(|owner| owner.capability.code == "read.zone-count")
                .flat_map(|owner| &owner.locations)
                .any(|owner| {
                    location
                        .ir_path
                        .starts_with(&format!("{}/selector/", owner.ir_path))
                })
            || requirements
                .required
                .iter()
                .filter(|owner| {
                    matches!(
                        owner.capability.code,
                        "shape.Action.Search" | "shape.Predicate.HasAbility"
                    )
                })
                .flat_map(|owner| &owner.locations)
                .any(|owner| location.ir_path.starts_with(&format!("{}/", owner.ir_path)))
    })
}

fn bounds(printed: Cardinality, available: usize, conditional: bool) -> Result<Cardinality> {
    let available = u64::try_from(available).map_err(invalid)?;
    Ok(Cardinality {
        minimum: Nat(if conditional {
            0
        } else {
            printed.minimum.0.min(available)
        }),
        maximum: Some(Nat(printed
            .maximum
            .map_or(available, |n| n.0.min(available)))),
    })
}

pub(super) fn matches_keyword(game: &Game, id: &str, keyword: KeywordId) -> Result<bool> {
    game.require_internal_abilities(id, "search keyword")?;
    if matches!(
        keyword,
        KeywordId::EarthRite
            | KeywordId::Lastword
            | KeywordId::QuickActivation
            | KeywordId::QuickSpell
    ) {
        return keywords::matches(game, id, keyword);
    }
    if let Some(name) = super::grant::keyword(keyword)
        && game.object(id)?.zone == "field"
    {
        return Ok(game.keywords(id)?.contains(name));
    }
    Ok(game
        .internal_characteristic_abilities(id)?
        .iter()
        .any(|ability| {
            ability.printed_keyword() == Some(keyword)
                || (keyword == KeywordId::Evolution
                    && matches!(
                        ability.node.source.origin,
                        AbilityOrigin::Keyword {
                            keyword: KeywordId::Evolution,
                            ..
                        }
                    ))
        }))
}

pub(super) fn matches_candidate(
    game: &Game,
    id: &str,
    condition: &super::conditions::PreparedCondition,
) -> Result<bool> {
    super::conditions::candidate::matches(condition, game, id)
}

impl Game {
    #[expect(
        clippy::too_many_lines,
        reason = "All private domains and constraints are frozen before the one search question."
    )]
    pub(super) fn internal_search(
        &mut self,
        execution: &mut Execution,
        instruction: Box<Instruction>,
    ) -> Result<()> {
        let Action::Search {
            decision,
            player,
            deck: deck_player,
            candidate,
            filter,
            cardinality,
            groups,
            destination,
            ..
        } = &instruction.action
        else {
            return Err(unsupported("search action"));
        };
        let player = execution.player(self, player)?;
        if execution.player(self, deck_player)? != player {
            return Err(unsupported("searching another player's deck"));
        }
        let (totals, count_cap) = search_bounds(
            groups
                .as_ref()
                .map_or(&[][..], |constraint| constraint.aggregate_bounds.as_slice()),
        )?;
        let count_cap = count_cap
            .map(|value| {
                let Int(count) = execution.integer(self, value)?;
                u64::try_from(count).map(Nat).map_err(invalid)
            })
            .transpose()?;
        if count_cap == Some(Nat(0)) {
            execution.receipts.insert(
                instruction.receipt,
                InstructionOutcome::Search(SearchOutcome {
                    found: vec![],
                    revealed: vec![],
                    moved: vec![],
                }),
            );
            return Ok(());
        }
        let cap_count = |mut bounds: Cardinality| {
            if let Some(maximum) = count_cap {
                bounds.maximum = Some(Nat(bounds
                    .maximum
                    .map_or(maximum.0, |printed| printed.0.min(maximum.0))));
            }
            bounds
        };
        let seat = seat_name(player)?;
        let deck = self.internal_known_deck(seat)?;
        match destination {
            Some(
                SearchDestination::Single { movement }
                | SearchDestination::OptionalSelfReplacement { movement, .. },
            ) => {
                self.internal_search_destination(execution, &movement.to, player)?;
            }
            Some(SearchDestination::Partition { .. }) => {}
            _ => return Err(unsupported("search destination")),
        }
        let plan = super::conditions::ConditionPlan::compile(
            filter,
            *candidate,
            super::conditions::Policy::Search,
        )?;
        let conditional = plan.conditional() || groups.is_some();
        let condition = plan.prepare(Some(&super::conditions::candidate::Operands {
            game: self,
            execution,
        }))?;
        let mut eligible = Vec::new();
        for id in &deck {
            let object = self.object(id)?;
            if object.owner != seat || object.controller != seat || object.zone != "deck" {
                return Err(unsupported("search deck membership"));
            }
            if matches_candidate(self, id, &condition)? {
                eligible.push((execution.reference(self, id)?, object.card.as_str()));
            }
        }
        // A hypothetical search must not carry the real deck's object identities into its handles.
        if self.replay.deal.is_some() {
            eligible.sort_by_key(|(_, printing)| *printing);
        } else {
            eligible.sort_unstable_by_key(|(object, _)| object.id);
        }
        let members: Vec<_> = eligible.into_iter().map(|(object, _)| object).collect();
        let cards = members
            .iter()
            .enumerate()
            .map(|(index, &object)| {
                let id = execution.object_id(object)?;
                Ok(OrderCard {
                    handle: u64::try_from(index).map_err(invalid)?,
                    card: self.object(id)?.card.clone(),
                    name: self.card_name(id)?,
                    object: None,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let (group_members, domain_groups) = if let Some(constraint) = groups {
            let mut domains = Vec::new();
            let mut views = Vec::new();
            for group in &constraint.groups {
                let Selector::Zone {
                    binding, predicate, ..
                } = &group.selector
                else {
                    return Err(unsupported("search group"));
                };
                let predicate = super::conditions::ConditionPlan::compile(
                    predicate,
                    *binding,
                    super::conditions::Policy::Search,
                )?
                .prepare(Some(&super::conditions::candidate::Operands {
                    game: self,
                    execution,
                }))?;
                let mut domain = Vec::new();
                let mut handles = Vec::new();
                for (index, &object) in members.iter().enumerate() {
                    if matches_candidate(self, execution.object_id(object)?, &predicate)? {
                        domain.push(object);
                        handles.push(u64::try_from(index).map_err(invalid)?);
                    }
                }
                views.push(SearchGroup {
                    handles,
                    cardinality: bounds(cap_count(group.cardinality), domain.len(), true)?,
                });
                domains.push(domain);
            }
            (Some(domains), Some(views))
        } else {
            (None, None)
        };
        let cardinality = bounds(cap_count(*cardinality), deck.len(), conditional)?;
        let domain = SearchDomain {
            cards,
            cardinality,
            groups: domain_groups,
        };
        let decision = *decision;
        let distinct_names = groups
            .as_ref()
            .is_some_and(|groups| groups.distinct_by == Some(ObjectProperty::Names));
        let cost_cap = match totals {
            CardTotals::Unbounded => None,
            CardTotals::OriginalCostAtMost(limit) => Some(limit),
            CardTotals::Unsupported => return Err(unsupported("search aggregate bound")),
        };
        let names = if distinct_names {
            members
                .iter()
                .map(|member| self.card_names(execution.object_id(*member)?))
                .collect::<Result<Vec<_>>>()?
        } else {
            vec![]
        };
        let facts = capture_facts(self, execution, &domain.cards, &members, player)?;
        let wait = SearchWait {
            links: CandidateLinks::capture(self, execution, members.iter().copied())?,
            instruction,
            player,
            deck,
            members,
            group_members,
            domain: domain.clone(),
            facts,
            snapshot: SnapshotId(self.state.ir_epoch.value()),
            conditional,
            distinct_names,
            names,
            cost_cap,
        };
        self.internal_wait(
            execution,
            decision,
            player,
            InputDomain::Search(domain),
            Wait::Search(wait),
        )
    }

    /// Distinct names and the original cost cap span every found card.
    fn internal_search_check_totals(
        &self,
        execution: &Execution,
        wait: &SearchWait,
        found: &[ObjectRef],
    ) -> Result<()> {
        let mut names = DistinctProperties::default();
        for object in found {
            let index = wait
                .members
                .iter()
                .position(|member| member == object)
                .ok_or_else(|| invalid("foreign search member"))?;
            if wait.distinct_names {
                let own = wait
                    .names
                    .get(index)
                    .ok_or_else(|| invalid("missing frozen search names"))?;
                if !names.insert_member(own.iter().map(|name| PropertyKey::Name(name))) {
                    return Err(invalid("search names must differ"));
                }
            }
        }
        if let Some(limit) = wait.cost_cap
            && !within_original_cost_cap(
                found
                    .iter()
                    .map(|object| search_original_cost(self, execution, *object)),
                limit,
                "search cost sum overflow",
            )?
        {
            return Err(invalid("search original cost total exceeds its cap"));
        }
        Ok(())
    }

    pub(super) fn internal_search_validate(
        &self,
        execution: &Execution,
        wait: &SearchWait,
        answer: SearchAnswer,
    ) -> Result<Vec<ObjectRef>> {
        let translate = |handles: Vec<u64>| {
            handles
                .into_iter()
                .map(|handle| {
                    wait.members
                        .get(usize::try_from(handle).map_err(invalid)?)
                        .copied()
                        .ok_or_else(|| invalid("foreign search handle"))
                })
                .collect::<Result<Vec<_>>>()
        };
        let answer = match answer {
            SearchAnswer::Ungrouped(handles) => SearchSelectionAnswer::Ungrouped {
                cards: translate(handles)?,
            },
            SearchAnswer::Grouped(groups) => SearchSelectionAnswer::Grouped {
                groups: groups
                    .into_iter()
                    .map(translate)
                    .collect::<Result<Vec<_>>>()?,
            },
        };
        if !answer.matches_domain(&wait.members, wait.group_members.as_deref()) {
            return Err(invalid("search answer does not match its frozen domain"));
        }
        let found = match &answer {
            SearchSelectionAnswer::Ungrouped { cards } => cards.clone(),
            SearchSelectionAnswer::Grouped { groups } => {
                let views = wait
                    .domain
                    .groups
                    .as_ref()
                    .ok_or_else(|| invalid("missing search groups"))?;
                for (cards, view) in groups.iter().zip(views) {
                    check_count(view.cardinality, cards.len(), "search group cardinality")?;
                }
                groups.iter().flatten().copied().collect()
            }
        };
        check_count(
            wait.domain.cardinality,
            found.len(),
            "search total cardinality",
        )?;
        self.internal_search_check_totals(execution, wait, &found)?;
        if let Action::Search {
            destination: Some(SearchDestination::Single { movement }),
            ..
        } = &wait.instruction.action
        {
            self.internal_search_check_move(execution, &found, &movement.to, wait.player)?;
        }
        if let Action::Search {
            destination:
                Some(SearchDestination::OptionalSelfReplacement {
                    predicate,
                    movement,
                    ..
                }),
            ..
        } = &wait.instruction.action
        {
            self.internal_search_replacement_validate(
                execution,
                &found,
                predicate,
                &movement.to,
                wait.player,
            )?;
        }
        Ok(in_search_order(&wait.members, &found))
    }

    #[expect(
        clippy::too_many_lines,
        reason = "The search transaction keeps reveal, frozen links and destination handoff together."
    )]
    pub(super) fn internal_search_answer(
        &mut self,
        execution: &mut Execution,
        wait: &SearchWait,
        found: Vec<ObjectRef>,
    ) -> Result<()> {
        for &object in &found {
            if self.object(execution.object_id(object)?)?.generation != object.generation.0 {
                return Err(invalid("stale search generation"));
            }
        }
        let seat = seat_name(wait.player)?;
        if self.internal_known_deck(seat)? != wait.deck
            || self.state.ir_epoch.value()
                != wait
                    .snapshot
                    .0
                    .checked_add(1)
                    .ok_or_else(|| invalid("search epoch overflow"))?
        {
            return Err(invalid("search snapshot changed"));
        }
        let views = found
            .iter()
            .map(|&object| RuntimeObjectView {
                object,
                snapshot: wait.snapshot,
            })
            .collect::<Vec<_>>();
        let ids = found
            .iter()
            .map(|&object| execution.object_id(object).map(str::to_owned))
            .collect::<Result<Vec<_>>>()?;
        self.internal_search_event(execution, wait.player)?;
        execution.record_fact(
            self,
            Fact::DeckSearched {
                player: wait.player,
            },
        );
        if wait.conditional {
            self.reveal(
                &ids,
                "all",
                &execution.frame(),
                RevealAccess::ExistingLocation,
            )?;
            execution.record_notice(
                self,
                &[Viewer::P1, Viewer::P2],
                super::NoticeKind::TemporaryReveal,
                &ids,
            )?;
        }
        let links = if wait.conditional {
            CandidateLinks::capture(self, execution, found.iter().copied())?
        } else {
            wait.links.clone()
        };
        let outcome = SearchOutcome {
            found: views.clone(),
            revealed: if wait.conditional { views } else { Vec::new() },
            moved: Vec::new(),
        };
        match &wait.instruction.action {
            Action::Search {
                destination: Some(SearchDestination::Single { movement }),
                ..
            } => {
                let field = FieldArrival {
                    posture: movement.initial_posture,
                    without_fanfare: suppresses_fanfare(&movement.entry_effects),
                };
                if let Some(partition) = self.internal_search_capacity(
                    execution,
                    &movement.to,
                    wait.player,
                    found.len(),
                )? {
                    return self.internal_search_partition(
                        execution,
                        PartitionContinuation {
                            links,
                            instruction: wait.instruction.clone(),
                            player: wait.player,
                            outcome,
                            remaining: found,
                            destinations: VecDeque::from([partition]),
                            next_handle: u64::try_from(wait.domain.cards.len()).map_err(invalid)?,
                            capacity_remainder: Some(movement.to.clone()),
                            arrival: field,
                        },
                    );
                }
                self.internal_search_arrival(
                    execution,
                    SearchArrival {
                        player: wait.player,
                        members: found,
                        to: movement.to.clone(),
                        field,
                        next: AfterArrival::Finish {
                            instruction: wait.instruction.clone(),
                            outcome,
                        },
                    },
                )
            }
            Action::Search {
                destination: Some(SearchDestination::Partition { destinations }),
                ..
            } => self.internal_search_partition(
                execution,
                PartitionContinuation {
                    links,
                    instruction: wait.instruction.clone(),
                    player: wait.player,
                    outcome,
                    remaining: found,
                    destinations: destinations.clone().into(),
                    next_handle: u64::try_from(wait.domain.cards.len()).map_err(invalid)?,
                    capacity_remainder: None,
                    arrival: FieldArrival::default(),
                },
            ),
            Action::Search {
                destination: Some(SearchDestination::OptionalSelfReplacement { .. }),
                ..
            } => {
                self.internal_search_replacement(execution, &wait.instruction, wait.player, outcome)
            }
            _ => Err(unsupported("search movement continuation")),
        }
    }

    pub(super) fn internal_search_arrival(
        &mut self,
        execution: &mut Execution,
        arrival: SearchArrival,
    ) -> Result<()> {
        let (_, kind) = self.internal_search_destination(execution, &arrival.to, arrival.player)?;
        let choose_posture = kind == ZoneKind::Field
            && arrival.field.posture.is_none()
            && self.movement_free_spaces(arrival.player, kind)? > 0;
        if choose_posture {
            // Collect choices before committing the simultaneous field movement.
            for &member in &arrival.members {
                let id = execution.object_id(member)?.to_owned();
                if self.internal_ward_entry_choice(execution, &id, Some(&arrival))? {
                    return Ok(());
                }
            }
        }
        let moved = self.internal_search_move_with_arrival(
            execution,
            &arrival.members,
            &arrival.to,
            arrival.player,
            arrival.field,
        )?;
        if choose_posture {
            for member in &moved {
                if member.after.is_some() {
                    self.internal_ward_entry_posture(execution, member.before)?;
                }
            }
        }
        match arrival.next {
            AfterArrival::Finish {
                instruction,
                outcome,
            } => self.internal_search_finish(
                execution,
                &instruction,
                arrival.player,
                SearchOutcome { moved, ..outcome },
            ),
            AfterArrival::Partition(mut continuation) => {
                continuation.outcome.moved.extend(moved);
                self.internal_search_partition(execution, continuation)
            }
        }
    }

    fn internal_search_capacity(
        &self,
        execution: &Execution,
        to: &MoveDestination,
        player: PlayerId,
        count: usize,
    ) -> Result<Option<SearchPartition>> {
        let (_, kind) = self.internal_search_destination(execution, to, player)?;
        if !matches!(kind, ZoneKind::Ex | ZoneKind::Field) {
            return Ok(None);
        }
        let free = self.movement_free_spaces(player, kind)?;
        if free == 0 || count <= free {
            return Ok(None);
        }
        let available = Nat(u64::try_from(free).map_err(invalid)?);
        Ok(Some(SearchPartition {
            decision: DecisionId(0),
            zone: to.clone(),
            cardinality: Cardinality {
                minimum: available,
                maximum: Some(available),
            },
        }))
    }

    fn internal_search_failed(
        &self,
        execution: &Execution,
        found: &[ObjectRef],
        to: &MoveDestination,
        player: PlayerId,
    ) -> Result<Vec<MoveResult>> {
        let (_, kind) = self.internal_search_destination(execution, to, player)?;
        Ok(found
            .iter()
            .map(|&before| MoveResult {
                before,
                after: None,
                requested_to: RuntimeZoneRef { player, kind },
                requested_position: None,
                actual_to: None,
                actual_position: None,
                replacements: Vec::new(),
            })
            .collect())
    }

    fn internal_search_finish(
        &mut self,
        execution: &mut Execution,
        instruction: &Instruction,
        player: PlayerId,
        outcome: SearchOutcome,
    ) -> Result<()> {
        let seat = seat_name(player)?;
        let remaining = self.internal_known_deck(seat)?;
        self.shuffle(seat, &remaining)?;
        execution.retain_look_viewers(|_| false);
        execution.record_fact(self, Fact::Shuffled { player });
        execution
            .receipts
            .insert(instruction.receipt, InstructionOutcome::Search(outcome));
        Ok(())
    }

    fn internal_search_partition(
        &mut self,
        execution: &mut Execution,
        mut continuation: PartitionContinuation,
    ) -> Result<()> {
        while let Some(mut partition) = continuation.destinations.pop_front() {
            // Empty segments consume no token, but never skip a nonempty singleton question.
            if continuation.remaining.is_empty() {
                continue;
            }
            let (_, kind) =
                self.internal_search_destination(execution, &partition.zone, continuation.player)?;
            if matches!(kind, ZoneKind::Ex | ZoneKind::Field) {
                let free = u64::try_from(self.movement_free_spaces(continuation.player, kind)?)
                    .map_err(invalid)?;
                partition.cardinality.minimum = Nat(partition.cardinality.minimum.0.min(free));
                partition.cardinality.maximum = Some(Nat(partition
                    .cardinality
                    .maximum
                    .map_or(free, |n| n.0.min(free))));
            }
            let mut cards = Vec::new();
            for &object in &continuation.remaining {
                let id = execution.object_id(object)?;
                let handle = continuation.next_handle;
                continuation.next_handle = handle
                    .checked_add(1)
                    .ok_or_else(|| invalid("search handle overflow"))?;
                cards.push(OrderCard {
                    handle,
                    card: self.object(id)?.card.clone(),
                    name: self.card_name(id)?,
                    object: None,
                });
            }
            let domain = SearchPartitionDomain {
                cards,
                cardinality: bounds(partition.cardinality, continuation.remaining.len(), false)?,
            };
            let player = continuation.player;
            let decision = partition.decision;
            let facts = SearchPartitionFacts {
                candidates: capture_facts(
                    self,
                    execution,
                    &domain.cards,
                    &continuation.remaining,
                    player,
                )?,
                destination: SelectionDestination {
                    player: viewer(seat_name(player)?)?,
                    zone: match kind {
                        ZoneKind::Hand => ObservedZone::Hand,
                        ZoneKind::Cemetery => ObservedZone::Cemetery,
                        ZoneKind::Ex => ObservedZone::Ex,
                        ZoneKind::Field => ObservedZone::Field,
                        _ => return Err(unsupported("search allocation destination")),
                    },
                },
                position: None,
                // Validation canonicalizes the set; the answer does not choose a placement sequence.
                ordered: false,
                // Unselected members stay in the deck until the next continuation.
                remainder_destination: None,
            };
            let wait = PartitionWait {
                continuation,
                partition,
                domain: domain.clone(),
                deck: self.internal_known_deck(seat_name(player)?)?,
                snapshot: SnapshotId(self.state.ir_epoch.value()),
                facts,
            };
            return self.internal_wait(
                execution,
                decision,
                player,
                InputDomain::SearchPartition(domain),
                Wait::SearchPartition(wait),
            );
        }
        if let Some(to) = &continuation.capacity_remainder {
            continuation
                .outcome
                .moved
                .extend(self.internal_search_failed(
                    execution,
                    &continuation.remaining,
                    to,
                    continuation.player,
                )?);
        }
        self.internal_search_finish(
            execution,
            &continuation.instruction,
            continuation.player,
            continuation.outcome,
        )
    }

    pub(super) fn internal_search_partition_validate(
        &self,
        execution: &Execution,
        wait: &PartitionWait,
        handles: &[u64],
    ) -> Result<Vec<ObjectRef>> {
        let cards = handles
            .iter()
            .map(|handle| {
                let index = wait
                    .domain
                    .cards
                    .iter()
                    .position(|card| card.handle == *handle)
                    .ok_or_else(|| invalid("foreign partition handle"))?;
                Ok(wait.continuation.remaining[index])
            })
            .collect::<Result<Vec<_>>>()?;
        if !(SearchPartitionAnswer {
            cards: cards.clone(),
        })
        .matches_remainder(&wait.continuation.remaining, wait.domain.cardinality)
        {
            return Err(invalid("partition answer does not match its remainder"));
        }
        self.internal_search_check_move(
            execution,
            &cards,
            &wait.partition.zone,
            wait.continuation.player,
        )?;
        Ok(in_search_order(&wait.continuation.remaining, &cards))
    }

    pub(super) fn internal_search_partition_answer(
        &mut self,
        execution: &mut Execution,
        wait: &PartitionWait,
        cards: Vec<ObjectRef>,
    ) -> Result<()> {
        if self.internal_known_deck(seat_name(wait.continuation.player)?)? != wait.deck
            || self.state.ir_epoch.value()
                != wait
                    .snapshot
                    .0
                    .checked_add(1)
                    .ok_or_else(|| invalid("partition epoch overflow"))?
        {
            return Err(invalid("partition snapshot changed"));
        }
        for &object in &wait.continuation.remaining {
            if self.object(execution.object_id(object)?)?.generation != object.generation.0 {
                return Err(invalid("stale partition generation"));
            }
        }
        let mut continuation = wait.continuation.clone();
        // Allocation consumes members even if a future admitted movement can fail.
        continuation
            .remaining
            .retain(|object| !cards.contains(object));
        self.internal_search_arrival(
            execution,
            SearchArrival {
                player: continuation.player,
                members: cards,
                to: wait.partition.zone.clone(),
                field: continuation.arrival,
                next: AfterArrival::Partition(continuation),
            },
        )
    }

    fn internal_search_destination(
        &self,
        execution: &Execution,
        to: &MoveDestination,
        player: PlayerId,
    ) -> Result<(&'static str, ZoneKind)> {
        match to {
            MoveDestination::Owners {
                zone: OwnerZone::Banish,
            } => Ok(("banish", ZoneKind::Banish)),
            MoveDestination::Owners {
                zone: OwnerZone::Hand,
            } => Ok(("hand", ZoneKind::Hand)),
            MoveDestination::Owners {
                zone: OwnerZone::Cemetery,
            } => Ok(("cemetery", ZoneKind::Cemetery)),
            MoveDestination::Shared { zone }
                if execution.player(self, &zone.player)? == player
                    && matches!(zone.kind, ZoneKind::Field | ZoneKind::Ex) =>
            {
                Ok((zone_name(zone.kind)?, zone.kind))
            }
            _ => Err(unsupported("search destination owner")),
        }
    }

    fn internal_search_check_move(
        &self,
        execution: &Execution,
        found: &[ObjectRef],
        to: &MoveDestination,
        player: PlayerId,
    ) -> Result<()> {
        let (_, kind) = self.internal_search_destination(execution, to, player)?;
        if kind == ZoneKind::Field && self.movement_free_spaces(player, kind)? > 0 {
            for &object in found {
                if self
                    .object_type(execution.object_id(object)?)?
                    .contains("スペル")
                {
                    return Err(unsupported("putting a found spell onto the field"));
                }
            }
        }
        Ok(())
    }

    pub(super) fn internal_search_move(
        &mut self,
        execution: &mut Execution,
        found: &[ObjectRef],
        to: &MoveDestination,
        player: PlayerId,
        initial_posture: Option<Posture>,
    ) -> Result<Vec<MoveResult>> {
        self.internal_search_move_with_arrival(
            execution,
            found,
            to,
            player,
            FieldArrival {
                posture: initial_posture,
                without_fanfare: false,
            },
        )
    }

    fn internal_search_move_with_arrival(
        &mut self,
        execution: &mut Execution,
        found: &[ObjectRef],
        to: &MoveDestination,
        player: PlayerId,
        arrival: FieldArrival,
    ) -> Result<Vec<MoveResult>> {
        let (zone, kind) = self.internal_search_destination(execution, to, player)?;
        let seat = seat_name(player)?;
        if matches!(kind, ZoneKind::Ex | ZoneKind::Field)
            && self.movement_free_spaces(player, kind)? == 0
        {
            return self.internal_search_failed(execution, found, to, player);
        }
        if kind == ZoneKind::Field {
            for &before in found {
                if self
                    .object_type(execution.object_id(before)?)?
                    .contains("スペル")
                {
                    return Err(unsupported("putting a found spell onto the field"));
                }
            }
        }
        if kind == ZoneKind::Banish {
            let (moved, _) = self.internal_move_members(
                execution,
                found,
                zone,
                kind,
                MoveMethod::Banish,
                true,
                None,
                None,
            )?;
            return Ok(moved);
        }
        let moved = self.internal_put_with_arrival(execution, found, zone, kind, arrival)?;
        if kind == ZoneKind::Hand {
            for movement in &moved {
                let id = execution.object_id(movement.before)?;
                let state = &mut *self.state;
                for (viewer, knowledge) in state.knowledge.iter_mut() {
                    if viewer.name() != seat {
                        knowledge.forget_location(&state.objects, id);
                    }
                }
            }
        }
        Ok(moved)
    }
}

fn zone_name(kind: ZoneKind) -> Result<&'static str> {
    match kind {
        ZoneKind::Field => Ok("field"),
        ZoneKind::Ex => Ok("ex"),
        _ => Err(unsupported("search capacity zone")),
    }
}

#[cfg(feature = "runner")]
impl Game {
    pub(crate) fn referee_search_member(&self, actor: Viewer, handle: u64) -> Option<&str> {
        // Only the replay runner needs frozen fixture labels for hidden candidates.
        self.replay.node.as_ref()?;
        let execution = self.typed.as_ref()?;
        let (question, Wait::Search(wait)) = execution.waiting.as_ref()? else {
            return None;
        };
        if question.actor != actor.player() {
            return None;
        }
        let member = wait.members.get(usize::try_from(handle).ok()?)?;
        execution.object_id(*member).ok()
    }

    pub(crate) fn referee_ward_member(&self, actor: Viewer) -> Option<&str> {
        // Only the replay runner needs to match a hidden entrant to its fixture label.
        self.replay.node.as_ref()?;
        let execution = self.typed.as_ref()?;
        let (question, Wait::WardEntry { reference, .. }) = execution.waiting.as_ref()? else {
            return None;
        };
        if question.actor != actor.player() {
            return None;
        }
        execution.object_id(*reference).ok()
    }
}

impl SearchWait {
    pub(in crate::game::internal) fn player_question(
        &self,
        game: &Game,
        execution: &Execution,
        actor: Viewer,
        domain: &SearchDomain,
    ) -> Result<SearchQuestion> {
        let references = self.members.iter().copied().map(Some).collect::<Vec<_>>();
        let mut cards = game.player_cards(actor, &domain.cards, &references, &self.links)?;
        if self.distinct_names {
            if cards.len() != self.names.len() {
                return Err(invalid("missing frozen search rules names"));
            }
            for (card, names) in cards.iter_mut().zip(&self.names) {
                card.rules_names = Some(names.clone());
            }
        }
        if self.cost_cap.is_some() {
            for (card, reference) in cards.iter_mut().zip(&self.members) {
                card.original_cost = Some(search_original_cost(game, execution, *reference)?);
            }
        }
        Ok(SearchQuestion {
            cards,
            facts: Some(self.facts.clone()),
            cardinality: domain.cardinality,
            groups: domain.groups.as_ref().map(|groups| {
                groups
                    .iter()
                    .map(|group| SelectionGroup {
                        handles: group.handles.clone(),
                        cardinality: group.cardinality,
                    })
                    .collect()
            }),
            distinct_names: self.distinct_names,
            maximum_original_cost: self.cost_cap,
        })
    }
}

impl PartitionWait {
    pub(in crate::game::internal) fn player_question(
        &self,
        game: &Game,
        actor: Viewer,
        domain: &SearchPartitionDomain,
    ) -> Result<SearchPartitionQuestion> {
        let references = self
            .continuation
            .remaining
            .iter()
            .copied()
            .map(Some)
            .collect::<Vec<_>>();
        Ok(SearchPartitionQuestion {
            selection: PartitionQuestion {
                cards: game.player_cards(
                    actor,
                    &domain.cards,
                    &references,
                    &self.continuation.links,
                )?,
                cardinality: domain.cardinality,
            },
            facts: Some(self.facts.clone()),
        })
    }
}

fn search_original_cost(game: &Game, execution: &Execution, reference: ObjectRef) -> Result<i64> {
    game.internal_printed_cost(execution.object_id(reference)?)?
        .amount()
}

fn capture_facts(
    game: &Game,
    execution: &Execution,
    cards: &[OrderCard],
    members: &[ObjectRef],
    player: PlayerId,
) -> Result<SearchFacts> {
    if cards.len() != members.len() {
        return Err(invalid("incomplete search candidate facts"));
    }
    Ok(SearchFacts {
        origin: SelectionDestination {
            player: viewer(seat_name(player)?)?,
            zone: ObservedZone::Deck,
        },
        faces: cards
            .iter()
            .zip(members)
            .map(|(card, member)| {
                Ok((
                    card.handle,
                    game.physical_card_face(execution.object_id(*member)?)?,
                ))
            })
            .collect::<Result<_>>()?,
    })
}
