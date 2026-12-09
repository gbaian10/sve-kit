use super::super::card::printed::{PrintedPlan, PrintedSet};
use super::super::card::triggers::{ObserverFilters, movement_observer};
use super::super::copy_on_write::CopyOnWrite;
use super::super::{Result, invalid, tokens};
use crate::game::memo::Shared;
use crate::ir::AbilityQualification;
use crate::ir::events::damage::DamageFilter;
use crate::ir::events::discard::DiscardFilter;
use crate::ir::events::played::PlayedFilter;
use crate::ir::events::subject::SubjectFilter;
use crate::ir::events::subscriptions;
use crate::ir::history_turn::source_link::SourceLink;
use crate::ir::lowering::CurrentCardProgram;
use crate::ir::printed_keywords;
use crate::ir::static_declarations::{self, Family};
use crate::ir::walk::{self, NodeRef, Traversal, Visitor};
use crate::ir::{
    Ability, AbilityId, Action, CardProgram, CharacteristicPatch, CostSpec, Effect, EventPattern,
    FaceId, GrantedAbility, Instruction, InstructionId, KeywordId, Located, NatFrozen, Node,
    Program, ReceiptId, SourceSpan, SpellCountTime, TriggerCondition, WellFormedCardProgram,
    WellFormedProgram, ZoneKind,
};
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use core::fmt;
use core::ops::Deref;
use std::sync::OnceLock;

#[derive(Clone, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "The flags describe independent properties of a card's admitted definitions."
)]
pub(crate) struct AdmittedCard {
    checked: Arc<WellFormedCardProgram>,
    abilities: BTreeMap<usize, Vec<PlannedAbility>>,
    // Each face's current printed abilities, indexed by on the field and then by Union Burst
    // enabled; built once here instead of on every fact recomputation.
    printed: BTreeMap<usize, [[Arc<PrintedSet>; 2]; 2]>,
    observes_payment_pp: bool,
    front_has_static_grant: bool,
    front_observes_damage: bool,
    front_phase_zones: Vec<ZoneKind>,
    pub(crate) needs_damage_context: bool,
    pub(crate) grants_drain: bool,
    pub(crate) grants_definition: bool,
    observed: ObservedEvents,
}

/// Whether any definition can observe these events, so a game without such observers skips
/// their scans. A compound trigger may observe any event, so the accessors count it apart.
#[derive(Clone, Copy, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Each flag answers one independent event scan."
)]
struct ObservedEvents {
    compound: bool,
    entry: bool,
    play: bool,
    arrival: bool,
    departure: bool,
    discard: bool,
}

// Each face's current printed abilities for every combination of on the field and Union
// Burst enabled, so recomputing a holder's facts only shares one of them.
fn printed_variants(
    abilities: &BTreeMap<usize, Vec<PlannedAbility>>,
) -> BTreeMap<usize, [[Arc<PrintedSet>; 2]; 2]> {
    abilities
        .iter()
        .map(|(face, planned)| {
            let variant = |field: bool, ub_enabled: bool| {
                Arc::new(PrintedSet::new(Shared::new(
                    planned
                        .iter()
                        .filter(|ability| printed_now(ability, field, ub_enabled))
                        .map(|ability| PrintedPlan::new(ability.clone()))
                        .collect(),
                )))
            };
            (
                *face,
                [
                    [variant(false, false), variant(false, true)],
                    [variant(true, false), variant(true, true)],
                ],
            )
        })
        .collect()
}

// A printed keyword acts only on the field, and a Union Burst only while it is enabled.
fn printed_now(ability: &PlannedAbility, field: bool, ub_enabled: bool) -> bool {
    (ability.printed_keyword().is_none() || field)
        && (ability.node.qualification != AbilityQualification::UnionBurst || ub_enabled)
}

fn contains_event(pattern: &EventPattern, matches: impl Fn(&EventPattern) -> bool + Copy) -> bool {
    match pattern {
        EventPattern::AnyOf { patterns } => patterns
            .iter()
            .any(|branch| contains_event(branch, matches)),
        pattern => matches(pattern),
    }
}

fn needs_damage_occurrence(ability: &Ability) -> bool {
    let event = ability.trigger.as_ref().map(|trigger| &trigger.on);
    // Source-linked departures also read the damage occurrence.
    subscriptions::compound(ability)
        || matches!(
            event,
            Some(TriggerCondition::Event {
                pattern: EventPattern::Damage { .. }
            })
        )
        || matches!(
            event,
            Some(TriggerCondition::Event {
                pattern: EventPattern::LeaveField { binding, predicate }
            }) if SourceLink::parse(*binding, predicate).is_some()
        )
}

impl ObservedEvents {
    fn of(abilities: &BTreeMap<usize, Vec<PlannedAbility>>) -> Self {
        let planned = || abilities.values().flatten();
        Self {
            compound: planned().any(|ability| subscriptions::compound(&ability.node)),
            entry: planned().any(|ability| ability.entry_filter().is_some()),
            play: planned().any(PlannedAbility::observes_play),
            arrival: planned().any(|ability| movement_observer(ability, false)),
            departure: planned().any(|ability| movement_observer(ability, true)),
            discard: planned().any(|ability| ability.discard_filter().is_some()),
        }
    }
}

impl AdmittedCard {
    pub(super) fn compile(
        checked: &WellFormedCardProgram,
        ordinal: impl Fn(&FaceId) -> Result<usize>,
    ) -> Result<Self> {
        let checked = Arc::new(checked.clone());
        let mut abilities = BTreeMap::<_, Vec<_>>::new();
        for (index, definition) in checked.card().abilities.iter().enumerate() {
            let (face, _) = super::super::card::printed_origin(&definition.node.source.origin)?;
            abilities
                .entry(ordinal(face)?)
                .or_default()
                .push(PlannedAbility::from_definition(
                    Definition::Card {
                        owner: Arc::clone(&checked),
                        index,
                    },
                    definition,
                )?);
        }
        let observes_payment_pp = checked
            .card()
            .abilities
            .iter()
            .any(super::super::card::payment_dependent);
        let front = abilities.get(&0).map_or(&[][..], Vec::as_slice);
        let front_has_static_grant = front
            .iter()
            .any(|ability| static_declarations::contains(&ability.node, Family::Grant));
        let mut front_observes_damage = false;
        let mut front_phase_zones = Vec::new();
        for ability in front {
            front_observes_damage |= ability.printed_keyword() == Some(KeywordId::Drain);
            let Some(trigger) = &ability.node.trigger else {
                continue;
            };
            let TriggerCondition::Event { pattern } = &trigger.on else {
                continue;
            };
            front_observes_damage |= trigger.active_zones == [ZoneKind::Field]
                && contains_event(pattern, |branch| {
                    matches!(branch, EventPattern::Damage { .. })
                });
            if contains_event(pattern, |branch| {
                matches!(branch, EventPattern::Phase { .. })
            }) {
                for zone in &trigger.active_zones {
                    if !front_phase_zones.contains(zone) {
                        front_phase_zones.push(*zone);
                    }
                }
            }
        }
        let needs_damage_context = checked
            .card()
            .abilities
            .iter()
            .any(|ability| needs_damage_occurrence(&ability.node));
        let mut grants_drain = false;
        let mut grants_definition = false;
        for effect in checked
            .card()
            .abilities
            .iter()
            .flat_map(|ability| &ability.node.declarations)
        {
            if let Effect::Continuous {
                patch:
                    CharacteristicPatch::GrantAbility {
                        abilities: granted_abilities,
                    },
                ..
            } = effect
            {
                for granted in granted_abilities {
                    match granted {
                        GrantedAbility::Keyword { keyword } => {
                            grants_drain |= *keyword == KeywordId::Drain;
                        }
                        GrantedAbility::Definition { .. } => grants_definition = true,
                    }
                }
            }
        }
        let observed = ObservedEvents::of(&abilities);
        let printed = printed_variants(&abilities);
        Ok(Self {
            checked,
            abilities,
            printed,
            observes_payment_pp,
            front_has_static_grant,
            front_observes_damage,
            front_phase_zones,
            needs_damage_context,
            grants_drain,
            grants_definition,
            observed,
        })
    }

    /// A definition observes field entries, or a compound trigger may.
    pub(in crate::game::internal) const fn observes_entry(&self) -> bool {
        self.observed.compound || self.observed.entry
    }

    /// A definition, or an ability one grants, observes card plays, or a compound trigger may.
    pub(in crate::game::internal) const fn observes_play(&self) -> bool {
        self.observed.compound || self.observed.play
    }

    /// A definition observes departures (`exit`) or EX arrivals, or a compound trigger may.
    pub(in crate::game::internal) const fn observes_movement(&self, exit: bool) -> bool {
        self.observed.compound
            || if exit {
                self.observed.departure
            } else {
                self.observed.arrival
            }
    }

    /// A definition has a compound trigger, which may observe any event.
    pub(in crate::game::internal) const fn compound(&self) -> bool {
        self.observed.compound
    }

    /// A definition observes discards; compound triggers are not counted.
    pub(in crate::game::internal) const fn observes_discard(&self) -> bool {
        self.observed.discard
    }

    pub(in crate::game::internal) const fn observes_payment_pp(&self) -> bool {
        self.observes_payment_pp
    }

    pub(in crate::game::internal) const fn front_has_static_grant(&self) -> bool {
        self.front_has_static_grant
    }

    pub(in crate::game::internal) const fn front_observes_damage(&self) -> bool {
        self.front_observes_damage
    }

    pub(in crate::game::internal) fn front_observes_phase(&self, zone: ZoneKind) -> bool {
        self.front_phase_zones.contains(&zone)
    }

    pub(crate) fn card(&self) -> &CardProgram {
        self.checked.card()
    }

    pub(in crate::game::internal) fn face_abilities(&self, face: usize) -> &[PlannedAbility] {
        self.abilities.get(&face).map_or(&[], Vec::as_slice)
    }

    /// The printed abilities of `face` that act now; `None` for a face without abilities.
    pub(in crate::game::internal) fn printed_set(
        &self,
        face: usize,
        field: bool,
        ub_enabled: bool,
    ) -> Option<Arc<PrintedSet>> {
        self.printed
            .get(&face)
            .and_then(|variants| variants.get(usize::from(field)))
            .and_then(|variants| variants.get(usize::from(ub_enabled)))
            .cloned()
    }

    pub(in crate::game::internal) fn granted(
        &self,
        parent: AbilityId,
        definition: &Located<Ability>,
    ) -> Result<PlannedAbility> {
        self.abilities
            .values()
            .flatten()
            .find(|ability| ability.node.id == parent)
            .ok_or_else(|| invalid("missing grant provider plan"))?
            .plan
            .granted(None, definition)
    }
    pub(in crate::game::internal) fn checked(&self) -> &WellFormedCardProgram {
        &self.checked
    }
    pub(in crate::game::internal) fn ability(
        &self,
        definition: &Located<Ability>,
    ) -> Result<PlannedAbility> {
        self.abilities
            .values()
            .flatten()
            .find(|ability| ability.located() == definition)
            .cloned()
            .ok_or_else(|| invalid("ability differs from admitted definition"))
    }
}

/// One accepted candidate with the admission work that reads nothing but its program.
///
/// Every printing and every selection sharing the candidate shares these results;
/// checks that read the snapshot or the game are repeated per printing and never stored.
pub(crate) struct CandidateAdmission {
    candidate: Arc<CurrentCardProgram>,
    compiled: OnceLock<Result<Arc<AdmittedCard>>>,
    abilities: Vec<OnceLock<Result<()>>>,
}

impl CandidateAdmission {
    pub(crate) fn new(candidate: Arc<CurrentCardProgram>) -> Self {
        let abilities = candidate
            .program
            .card()
            .abilities
            .iter()
            .map(|_| OnceLock::new())
            .collect();
        Self {
            candidate,
            compiled: OnceLock::new(),
            abilities,
        }
    }

    pub(crate) const fn candidate(&self) -> &Arc<CurrentCardProgram> {
        &self.candidate
    }

    pub(super) fn compiled(&self) -> Result<Arc<AdmittedCard>> {
        self.compiled
            .get_or_init(|| {
                AdmittedCard::compile(&self.candidate.program, |face| {
                    self.candidate
                        .face_ordinals
                        .get(&face.0)
                        .copied()
                        .ok_or_else(|| invalid("foreign current face"))
                })
                .map(Arc::new)
            })
            .clone()
    }

    pub(in crate::game::internal) fn ability_of(
        shared: Option<&Self>,
        index: usize,
        check: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        // A program admitted without an accepted candidate has nowhere to keep the outcome.
        let Some(shared) = shared else {
            return check();
        };
        shared
            .abilities
            .get(index)
            .ok_or_else(|| invalid("ability outside the accepted candidate"))?
            .get_or_init(check)
            .clone()
    }
}

impl fmt::Debug for CandidateAdmission {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The candidate is already printed by the selection that owns it.
        f.debug_struct("CandidateAdmission")
            .field("card_no", &self.candidate.card_no)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug)]
pub(in crate::game::internal) struct AdmittedProgram {
    checked: Arc<WellFormedProgram>,
    plan: Arc<BodyPlan>,
}
impl AdmittedProgram {
    pub(super) fn compile(checked: &WellFormedProgram, source: &SourceSpan) -> Result<Self> {
        Ok(Self {
            checked: Arc::new(checked.clone()),
            plan: Arc::new(BodyPlan::compile(checked.program(), source)?),
        })
    }
    pub(in crate::game::internal) fn program(&self) -> &Program {
        self.checked.program()
    }
    pub(in crate::game::internal) fn plan(&self) -> Arc<BodyPlan> {
        Arc::clone(&self.plan)
    }
}

#[derive(Clone)]
enum Definition {
    Card {
        owner: Arc<WellFormedCardProgram>,
        index: usize,
    },
    Owned(Arc<Located<Ability>>),
}
impl Definition {
    #[expect(
        clippy::indexing_slicing,
        reason = "The private index comes from enumerating this same immutable owner's abilities."
    )]
    fn located(&self) -> &Located<Ability> {
        match self {
            Self::Card { owner, index } => &owner.card().abilities[*index],
            Self::Owned(definition) => definition,
        }
    }
}
impl PartialEq for Definition {
    fn eq(&self, other: &Self) -> bool {
        self.located() == other.located()
    }
}
impl Eq for Definition {}
impl fmt::Debug for Definition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let definition = self.located();
        f.debug_struct("Definition")
            .field("id", &definition.node.id)
            .field("source", &definition.source)
            .finish_non_exhaustive()
    }
}

#[derive(Clone)]
pub(in crate::game::internal) struct PlannedAbility {
    definition: Definition,
    plan: Arc<BodyPlan>,
    // The structural keyword check rebuilds its IR, and the checked definition is immutable.
    printed_keyword: Option<KeywordId>,
    /// The definition's body, shared with every play prepared from this plan.
    body: Option<CopyOnWrite<Program>>,
    /// The definition's play costs, shared with every play prepared from this plan.
    play_costs: Arc<CostSpec>,
    /// The definition's event filters, parsed once instead of on every event.
    observers: Option<Arc<ObserverFilters>>,
}
// The body and event filters derive from the definition, so comparing it already covers them.
impl PartialEq for PlannedAbility {
    fn eq(&self, other: &Self) -> bool {
        self.definition == other.definition
            && self.plan == other.plan
            && self.printed_keyword == other.printed_keyword
    }
}
impl Eq for PlannedAbility {}
#[expect(
    clippy::missing_fields_in_debug,
    reason = "The body and event filters derive from the definition, whose tree dumps abbreviate."
)]
impl fmt::Debug for PlannedAbility {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PlannedAbility")
            .field("definition", &self.definition)
            .field("plan", &self.plan)
            .field("printed_keyword", &self.printed_keyword)
            .finish()
    }
}
impl Deref for PlannedAbility {
    type Target = Located<Ability>;
    fn deref(&self) -> &Self::Target {
        self.located()
    }
}
impl PlannedAbility {
    pub(super) fn compile(definition: &Located<Ability>) -> Result<Self> {
        Self::from_definition(Definition::Owned(Arc::new(definition.clone())), definition)
    }
    fn from_definition(owner: Definition, definition: &Located<Ability>) -> Result<Self> {
        let mut compiler = Compiler::new(&definition.source);
        compiler.root = true;
        if matches!(&owner, Definition::Card { .. }) {
            compiler.x = tokens::paid_x(&definition.node);
        }
        walk::ability(definition, &mut compiler);
        Ok(Self {
            definition: owner,
            plan: Arc::new(compiler.finish(definition.node.body.as_ref())?),
            printed_keyword: printed_keywords::card_declaration(&definition.node),
            body: definition.node.body.clone().map(CopyOnWrite::new),
            play_costs: play_costs(&definition.node),
            observers: observer_filters(&definition.node),
        })
    }
    pub(in crate::game::internal) fn event_alternatives(self) -> impl Iterator<Item = Self> {
        let (single, expanded) = self
            .compound_alternatives()
            .map_or_else(|| (Some(self), Vec::new()), |expanded| (None, expanded));
        single.into_iter().chain(expanded)
    }

    /// The single-event abilities a compound trigger is planned as; `None` for any other ability.
    pub(in crate::game::internal) fn compound_alternatives(&self) -> Option<Vec<Self>> {
        subscriptions::compound(&self.node).then(|| {
            subscriptions::alternatives(&self.node)
                .into_iter()
                .map(|node| {
                    let mut definition = self.located().clone();
                    definition.node = node;
                    Self {
                        printed_keyword: printed_keywords::card_declaration(&definition.node),
                        body: definition.node.body.clone().map(CopyOnWrite::new),
                        play_costs: play_costs(&definition.node),
                        observers: observer_filters(&definition.node),
                        definition: Definition::Owned(Arc::new(definition)),
                        plan: Arc::clone(&self.plan),
                    }
                })
                .collect()
        })
    }

    pub(in crate::game::internal) fn body_plan(&self) -> Arc<BodyPlan> {
        Arc::clone(&self.plan)
    }
    pub(in crate::game::internal) fn shared_body(&self) -> Option<CopyOnWrite<Program>> {
        self.body.clone()
    }
    /// The definition's play costs; empty when it has no play declaration.
    pub(in crate::game::internal) fn shared_play_costs(&self) -> Arc<CostSpec> {
        Arc::clone(&self.play_costs)
    }
    /// `DamageFilter::parse` of this definition's damage trigger, if it has one.
    pub(in crate::game::internal) fn damage_filter(&self) -> Option<&DamageFilter> {
        self.observers.as_deref()?.damage.as_ref()
    }
    /// The entry observers' subject filter of this definition, if it has one.
    pub(in crate::game::internal) fn entry_filter(&self) -> Option<&SubjectFilter> {
        self.observers.as_deref()?.entry.as_ref()
    }
    /// The movement observers' subject filter of this definition, if it has one.
    pub(in crate::game::internal) fn movement_filter(&self) -> Option<&SubjectFilter> {
        self.observers.as_deref()?.movement.as_ref()
    }
    /// The discard observers' filter of this definition, if it has one.
    pub(in crate::game::internal) fn discard_filter(&self) -> Option<&DiscardFilter> {
        self.observers.as_deref()?.discard.as_ref()
    }
    /// `played::filter` of this definition, if it observes card plays itself.
    pub(in crate::game::internal) fn played_filter(&self) -> Option<&PlayedFilter> {
        self.observers.as_deref()?.played.as_ref()
    }
    /// This definition or an ability it grants observes card plays.
    pub(in crate::game::internal) fn observes_play(&self) -> bool {
        self.observers
            .as_deref()
            .is_some_and(|filters| filters.observes_play)
    }
    pub(in crate::game::internal) fn located(&self) -> &Located<Ability> {
        self.definition.located()
    }

    pub(in crate::game::internal) fn reads_play_counts(&self) -> bool {
        self.plan.reads_play_counts
    }

    pub(in crate::game::internal) fn reads_subject_snapshot(&self) -> bool {
        self.plan.reads_subject_snapshot
    }

    pub(in crate::game::internal) const fn printed_keyword(&self) -> Option<KeywordId> {
        self.printed_keyword
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(in crate::game::internal) struct BodyPlan {
    tokens: BTreeMap<InstructionId, tokens::TokenPlan>,
    grants: Vec<(Option<Instruction>, PlannedAbility)>,
    delays: BTreeMap<InstructionId, (Instruction, Arc<Self>)>,
    unconditional_numbers: Vec<ReceiptId>,
    reads_play_counts: bool,
    reads_subject_snapshot: bool,
}

#[expect(
    clippy::missing_fields_in_debug,
    reason = "The derived snapshot flag is omitted to preserve rollback dumps."
)]
impl fmt::Debug for BodyPlan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BodyPlan")
            .field("tokens", &self.tokens)
            .field("grants", &self.grants)
            .field("delays", &self.delays)
            .field("unconditional_numbers", &self.unconditional_numbers)
            .field("reads_play_counts", &self.reads_play_counts)
            .finish()
    }
}

impl BodyPlan {
    fn compile(program: &Program, source: &SourceSpan) -> Result<Self> {
        let mut compiler = Compiler::new(source);
        walk::program(program, "", &mut compiler);
        compiler.finish(Some(program))
    }
    pub(in crate::game::internal) fn has_unconditional_number(&self, receipt: ReceiptId) -> bool {
        self.unconditional_numbers.contains(&receipt)
    }
    pub(in crate::game::internal) fn token(
        &self,
        instruction: &Instruction,
    ) -> Result<&tokens::TokenPlan> {
        self.tokens
            .get(&instruction.id)
            .filter(|plan| plan.instruction() == instruction)
            .ok_or_else(|| invalid("missing or foreign token plan"))
    }
    pub(in crate::game::internal) fn granted(
        &self,
        instruction: Option<&Instruction>,
        definition: &Located<Ability>,
    ) -> Result<PlannedAbility> {
        // Static declarations and installed continuous patches retain their provider's root.
        self.grants
            .iter()
            .find(|(owner, ability)| {
                let owner_matches = instruction.map_or_else(
                    || {
                        owner
                            .as_ref()
                            .is_none_or(|owner| !matches!(owner.action, Action::Grant { .. }))
                    },
                    |instruction| owner.as_ref() == Some(instruction),
                );
                owner_matches && ability.located().node == definition.node
            })
            .map(|(_, ability)| Self::relocate(ability, &definition.source))
            .ok_or_else(|| invalid("missing or foreign granted definition plan"))
    }
    fn relocate(ability: &PlannedAbility, source: &SourceSpan) -> PlannedAbility {
        if &ability.source == source {
            return ability.clone();
        }
        let mut definition = ability.located().clone();
        definition.source = source.clone();
        PlannedAbility {
            definition: Definition::Owned(Arc::new(definition)),
            plan: Arc::clone(&ability.plan),
            printed_keyword: ability.printed_keyword,
            body: ability.body.clone(),
            play_costs: Arc::clone(&ability.play_costs),
            observers: ability.observers.clone(),
        }
    }
    pub(in crate::game::internal) fn delayed(
        &self,
        instruction: &Instruction,
        callback: Located<Ability>,
    ) -> Result<PlannedAbility> {
        let (original, plan) = self
            .delays
            .get(&instruction.id)
            .filter(|(original, _)| original == instruction)
            .ok_or_else(|| invalid("missing or foreign delayed plan"))?;
        let Action::Delay {
            body,
            trigger,
            source,
            ..
        } = &original.action
        else {
            return Err(invalid("delayed plan action"));
        };
        if callback.node.body.as_ref() != Some(body)
            || callback.node.trigger.as_ref() != Some(trigger)
            || callback.node.source != *source
        {
            return Err(invalid("callback differs from admitted delayed definition"));
        }
        Ok(PlannedAbility {
            printed_keyword: printed_keywords::card_declaration(&callback.node),
            body: callback.node.body.clone().map(CopyOnWrite::new),
            play_costs: play_costs(&callback.node),
            observers: observer_filters(&callback.node),
            definition: Definition::Owned(Arc::new(callback)),
            plan: Arc::clone(plan),
        })
    }
}

fn play_costs(ability: &Ability) -> Arc<CostSpec> {
    Arc::new(ability.play.as_ref().map_or_else(
        || CostSpec::Ordered { steps: Vec::new() },
        |play| play.costs.clone(),
    ))
}

fn observer_filters(ability: &Ability) -> Option<Arc<ObserverFilters>> {
    ObserverFilters::parse(ability).map(Arc::new)
}

struct Compiler {
    x: Option<tokens::PaidX>,
    sources: Vec<SourceSpan>,
    root: bool,
    instructions: Vec<Instruction>,
    tokens: BTreeMap<InstructionId, tokens::TokenPlan>,
    grants: Vec<(Option<Instruction>, PlannedAbility)>,
    delays: BTreeMap<InstructionId, (Instruction, Arc<BodyPlan>)>,
    error: Option<crate::EngineFailure>,
    reads_play_counts: bool,
}
impl Compiler {
    fn new(source: &SourceSpan) -> Self {
        Self {
            x: None,
            sources: vec![source.clone()],
            root: false,
            instructions: vec![],
            tokens: BTreeMap::new(),
            grants: vec![],
            delays: BTreeMap::new(),
            error: None,
            reads_play_counts: false,
        }
    }
    fn finish(self, body: Option<&Program>) -> Result<BodyPlan> {
        if let Some(error) = self.error {
            return Err(error);
        }
        Ok(BodyPlan {
            tokens: self.tokens,
            grants: self.grants,
            delays: self.delays,
            unconditional_numbers: unconditional_numbers(body),
            reads_play_counts: self.reads_play_counts,
            reads_subject_snapshot: body.is_some_and(reads_subject_snapshot),
        })
    }
    fn observe(&mut self, node: NodeRef<'_>) -> Result<Traversal> {
        match node {
            NodeRef::Source(source) => self.sources.push(source.clone()),
            NodeRef::Ability(ability) => {
                if self.root {
                    self.root = false;
                } else {
                    let source = self
                        .sources
                        .last()
                        .ok_or_else(|| invalid("missing plan source"))?
                        .clone();
                    self.grants.push((
                        self.instructions.last().cloned(),
                        PlannedAbility::compile(&Located {
                            node: ability.clone(),
                            source,
                        })?,
                    ));
                    return Ok(Traversal::Skip);
                }
            }
            NodeRef::Instruction(instruction) => {
                self.instructions.push(instruction.clone());
                if matches!(instruction.action, Action::Token { .. }) {
                    self.tokens.insert(
                        instruction.id,
                        tokens::TokenPlan::compile(instruction, self.x)?,
                    );
                }
                if let Action::Delay { body, .. } = &instruction.action {
                    let source = self
                        .sources
                        .last()
                        .ok_or_else(|| invalid("missing delayed source"))?;
                    self.delays.insert(
                        instruction.id,
                        (
                            instruction.clone(),
                            Arc::new(BodyPlan::compile(body, source)?),
                        ),
                    );
                    return Ok(Traversal::Skip);
                }
            }
            NodeRef::NatFrozen(
                NatFrozen::SpellChain {
                    at: SpellCountTime::AtPlay,
                    ..
                }
                | NatFrozen::NecroCharge {
                    at: SpellCountTime::AtPlay,
                    ..
                },
            ) => self.reads_play_counts = true,
            NodeRef::CostSpec(_) => return Ok(Traversal::Skip),
            _ => {}
        }
        Ok(Traversal::Descend)
    }
}

/// Whether the body reads its event subject's unique name, event snapshot or LKI.
fn reads_subject_snapshot(body: &Program) -> bool {
    struct Reads(bool);
    impl Visitor for Reads {
        fn require(&mut self, code: &'static str, _path: &str) {
            self.0 |= matches!(
                code,
                "value.unique-name" | "value.event-snapshot" | "reference.lki"
            );
        }
    }
    let mut reads = Reads(false);
    walk::program(body, "", &mut reads);
    reads.0
}

fn unconditional_numbers(body: Option<&Program>) -> Vec<ReceiptId> {
    // A literal bound inside a branch can still expose which private path was taken.
    let mut numbers = Vec::new();
    for step in body.into_iter().flat_map(|program| &program.steps) {
        let Node::Instruction { instruction } = &step.node else {
            break;
        };
        if instruction.precondition.is_some() {
            break;
        }
        if matches!(instruction.action, Action::Look { .. }) {
            continue;
        }
        if !matches!(instruction.action, Action::Declare { .. }) {
            break;
        }
        numbers.push(instruction.receipt);
    }
    numbers
}
impl Visitor for Compiler {
    fn enter(&mut self, node: NodeRef<'_>, _path: &str) -> Traversal {
        if self.error.is_some() {
            return Traversal::Skip;
        }
        match self.observe(node) {
            Ok(traversal) => traversal,
            Err(error) => {
                self.error = Some(error);
                Traversal::Skip
            }
        }
    }
    fn leave(&mut self, node: NodeRef<'_>, _path: &str) {
        match node {
            NodeRef::Source(_) => {
                self.sources.pop();
            }
            NodeRef::Instruction(_) => {
                self.instructions.pop();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{
        AbilityKind, AbilityOrigin, AbilityQualification, AbilitySource, Binding, DelayedLifetime,
        Expr, FaceId, InstructionContext, Nat, Node, ObjectOperand, PlayerRef, Posture, ReceiptId,
        ScopeId, Selector, SpanFields, TokenDestination, TokenSpec, TokenTemplate, TokenTemplateId,
        TriggerSpec, ZoneKind, ZoneRef,
    };

    fn token_request() -> (SourceSpan, Instruction) {
        let source = SourceSpan::from(SpanFields {
            card_id: "synthetic".into(),
            card_no: "synthetic".into(),
            scope: "fragment".into(),
            owner: "card".into(),
            face: "0".into(),
            field: "text".into(),
            section: None,
            line: 1,
            fragment: Some("plan".into()),
            author_path: "/body".into(),
        });
        let instruction = Instruction {
            id: InstructionId(1),
            actor: PlayerRef::Controller {},
            source: AbilitySource {
                holder: ObjectOperand::SourceHolder {},
                origin: AbilityOrigin::Printed {
                    face: FaceId("0".into()),
                    line: Nat(1),
                },
                controller: PlayerRef::Controller {},
            },
            precondition: None,
            context: InstructionContext::Effect,
            receipt: ReceiptId(1),
            action: Action::Token {
                tokens: vec![TokenSpec {
                    template: TokenTemplate::Fixed {
                        template: TokenTemplateId("synthetic".into()),
                    },
                    count: Expr::Literal(Nat(1)),
                }],
                destination: TokenDestination::Single {
                    zone: Expr::Literal(ZoneRef {
                        player: PlayerRef::Controller {},
                        kind: ZoneKind::Ex,
                    }),
                },
                output: Binding::<Selector>::new(1, ScopeId(1)),
                initial_state: None,
                initial_posture: Posture::Standing,
                entry_effects: vec![],
            },
        };
        (source, instruction)
    }

    #[test]
    fn an_instruction_identity_cannot_authorize_a_different_token_request() {
        let (source, instruction) = token_request();
        let checked = WellFormedProgram::check(Program {
            scope: ScopeId(1),
            steps: vec![Located {
                node: Node::Instruction {
                    instruction: Box::new(instruction.clone()),
                },
                source: source.clone(),
            }],
        })
        .unwrap();
        let admitted = super::super::compile(&checked, &source).unwrap();
        let plan = admitted.plan();
        plan.token(&instruction).unwrap();
        let mut foreign = instruction.clone();
        foreign.id = InstructionId(2);
        plan.token(&foreign).unwrap_err();
        foreign.id = instruction.id;
        if let Action::Token { destination, .. } = &mut foreign.action {
            *destination = TokenDestination::Single {
                zone: Expr::Literal(ZoneRef {
                    player: PlayerRef::Controller {},
                    kind: ZoneKind::Field,
                }),
            };
        }
        plan.token(&foreign).unwrap_err();
    }

    #[test]
    fn delayed_callbacks_require_the_original_instruction_body_trigger_and_source() {
        let (source, mut instruction) = token_request();
        let body = Program {
            scope: ScopeId(2),
            steps: vec![],
        };
        let trigger = TriggerSpec::lastword(Binding::new(1, ScopeId(2)));
        instruction.action = Action::Delay {
            body: body.clone(),
            trigger: trigger.clone(),
            source: instruction.source.clone(),
            captures: vec![],
            lifetime: DelayedLifetime::Once {},
        };
        // This boundary test isolates plan pairing from backend shape admission.
        let plan = BodyPlan::compile(
            &Program {
                scope: ScopeId(1),
                steps: vec![Located {
                    source: source.clone(),
                    node: Node::Instruction {
                        instruction: Box::new(instruction.clone()),
                    },
                }],
            },
            &source,
        )
        .unwrap();
        let callback = Located {
            source,
            node: Ability {
                id: AbilityId(instruction.id.0),
                scope: body.scope,
                source: instruction.source.clone(),
                kind: AbilityKind::Triggered,
                qualification: AbilityQualification::Ordinary,
                active_zones: vec![],
                event_captures: vec![],
                play: None,
                trigger: Some(trigger),
                body: Some(body),
                declarations: vec![],
            },
        };
        plan.delayed(&instruction, callback.clone()).unwrap();
        let mut changed_body = callback.clone();
        changed_body.node.body.as_mut().unwrap().scope = ScopeId(3);
        plan.delayed(&instruction, changed_body).unwrap_err();
        let mut changed_trigger = callback.clone();
        changed_trigger
            .node
            .trigger
            .as_mut()
            .unwrap()
            .active_zones
            .clear();
        plan.delayed(&instruction, changed_trigger).unwrap_err();
        let mut changed_source = callback.clone();
        changed_source.node.source.controller = PlayerRef::Owner {};
        plan.delayed(&instruction, changed_source).unwrap_err();
        let mut foreign = instruction;
        foreign.receipt = ReceiptId(2);
        plan.delayed(&foreign, callback).unwrap_err();
    }
}
