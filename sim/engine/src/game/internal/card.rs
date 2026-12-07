use super::super::Step;
use super::processing;
use super::tokens::PaidX;
use super::{
    CandidateAdmission, Context, Execution, Fact, Game, InstructionOutcome, Progress, admission,
    player_id, seat_name, unsupported,
};
use super::{CostPaymentPurpose, CostStepPayment};
use crate::catalog::{PrintingSlot, RuntimeCards, SelectedEffects};
use crate::game::knowledge::PublishedKnowledge;
use crate::game::limit_break::TREASURE;
use crate::game::player::observation::AbilityQuota;
use crate::game::player::{AdmissionGapReason, Viewer};
use crate::ir::TurnOperation;
use crate::ir::attack_restrictions::is_required_static;
use crate::ir::dice as ir_dice;
use crate::ir::effect_evolution::projection;
use crate::ir::events::fusion as fusion_events;
use crate::ir::events::played::filter;
use crate::ir::history_turn::evolution_capture_header;
use crate::ir::kind_change as kind_patch;
use crate::ir::mixed_ex;
use crate::ir::names;
use crate::ir::play_restrictions::card_play_rule;
use crate::ir::quick::{card_permission, is_printed_quick, printed_activation};
use crate::ir::removal_restrictions as holder_removal;
use crate::ir::repeated_moves as ir_repeated_moves;
use crate::ir::reveal_cost as reveal_payment;
use crate::ir::shuffle;
use crate::ir::static_declarations::{self, Family};
use crate::ir::trigger_restrictions as trigger_permission;
use crate::ir::{
    Ability, AbilityCostPolicy, AbilityId, AbilityInstanceId, AbilityKind, AbilityOrigin,
    AbilityQualification, AbilitySource, Action, AssociationId, CardKind, CharacteristicPatch,
    Control, CostKind, CostSpec, DamageAmount, DiscardMode, Effect, ExecutionId, Expr, FaceId,
    Generation, GrantedAbility, Instruction, InstructionContext, Int, KeywordId, Located,
    MealRaceOperation, MoveReason, MoveSpec, Nat, Node, NumericChange, ObjectOperand, ObjectRef,
    PlayerId, PlayerRef, Posture, Quantity, QuantityUnit, Requirements, Resource,
    ResourceOperation, RideDriveOperation, RuleId, RuntimeAbilitySource, Selector, SourceSpan,
    StepwiseMode, WellFormedCardProgram, ZoneKind,
};
use crate::ir::{Bool, ChoiceDomain, Decision, PreconditionKind, PreconditionReason};
use crate::ir::{Characteristics, CostStep};
use crate::ir::{ConsumptionPoint, LimitSpec, ModeUse, PlaySpec};
use crate::ir::{TurnId, printed_keywords, stand_restrictions};
use crate::ir::{advance_entry, victory, x_pp};
use crate::ir::{
    battle_damage_basis, choice_rules, counter_caps, draw_restrictions, evolution_limits,
    spell_chain,
};
mod entry_posture;
mod move_replacement;
mod target_priority;
mod trigger_multiplicity;
use crate::{Result, invalid};
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::sync::Arc;
use core::slice::from_ref;
use core::{mem::take, ptr, result};
use serde::Serializer;
use serde::ser::Error as _;
use serde_json::json;

pub(in crate::game) mod ability_restrictions;
mod assumed;
pub(in crate::game) mod attack_restrictions;
mod costs;
mod effect_evolution;
mod evolution;
pub(in crate::game) use evolution::EvolutionDeclaration;
pub(super) use evolution::resource_association;
pub(super) mod exchange;
mod fanfare;
mod flip_cost;
mod fusion;
pub(super) mod hand_payment;
mod keywords;
pub(super) mod material;
pub(in crate::game::internal) mod nested;
pub(in crate::game) mod trigger_restrictions;
pub(super) use nested::ability::AbilityWait;
mod activation;
mod declarations;
pub(super) mod optional;
pub(super) mod other_costs;
pub(in crate::game::internal) mod play_restrictions;
mod preflight;
pub(super) mod prevention;
pub(in crate::game::internal) mod printed;
mod provider;
pub(super) mod quick;
mod removal_restrictions;
pub(in crate::game::internal) mod resource_entry;
mod resources;
mod reveal_cost;
mod static_keywords;
pub(in crate::game::internal) use static_keywords::payment_dependent;
pub(in crate::game::internal) mod triggers;
pub use triggers::{PendingOption, QuotaDomain, QuotaSelection};
pub(super) mod play;
pub(super) mod recipient_targets;
pub(super) mod selection;

pub use play::{CardEntry, CardPlay};
pub use selection::{TargetDomain, TargetRoleAssignment, TargetRoleDomain};

#[derive(Clone)]
enum ActivationKey {
    Definition(AbilityId),
    Instance(AbilityInstanceId),
    Effective {
        definition: AbilityId,
        grant: Option<Box<super::grant::GrantOrigin>>,
    },
}

/// Explicit authority boundary after a complete ability resolution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResumeStage {
    /// Choose and resolve authority-produced pending occurrences before another player action.
    Pending,
    /// Run state-based checks before accepting another player action.
    CheckTiming,
}

/// Committed authority facts; no player or wire serialization.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Activation {
    /// Authority-allocated producer for this attempt.
    pub execution: ExecutionId,
    /// Instance and source fixed at activation.
    pub source: RuntimeAbilitySource,
    /// Complete body receipts and ordered play/body/resolve facts.
    pub progress: Progress,
    /// The next rules stage, also retained by the game.
    pub resume: ResumeStage,
}

type PrintedInstanceKey = (String, u64, String, usize, AbilityId);

#[derive(Clone, Debug, Default)]
pub(in crate::game) struct CardRuntime {
    selected: bool,
    pub(in crate::game::internal) kind_changes: Vec<super::kind_change::Installed>,
    pub(in crate::game::internal) definitions: Arc<RuntimeCards>,
    resources: BTreeMap<String, String>,
    unadmitted: BTreeSet<String>,
    pub(in crate::game::internal) instances: Arc<BTreeMap<PrintedInstanceKey, AbilityInstanceId>>,
    pub(in crate::game::internal) keyword_instances:
        BTreeMap<(String, u64, super::grant::GrantOrigin, AbilityId), AbilityInstanceId>,
    pub(in crate::game::internal) granted_definitions:
        BTreeMap<(String, AbilityId), admission::PlannedAbility>,
    links: BTreeMap<(u64, u64, u64, u64), AssociationId>,
    quotas: BTreeMap<(AbilityInstanceId, ConsumptionPoint), (TurnId, u64)>,
    mode_uses: Vec<ModeUse>,
    delayed: Vec<triggers::delayed::Installed>,
    pub(in crate::game::internal) next_instance: u64,
    rule_ids: BTreeMap<String, RuleId>,
    pub(in crate::game) control: ExecutionControl,
    pub(in crate::game::internal) banish_play: BTreeMap<u32, play_restrictions::BanishPermission>,
    pub(in crate::game::internal) phase_restrictions: Vec<super::phase_restrictions::Installed>,
    pub(in crate::game::internal) other_costs: Vec<other_costs::InstalledCost>,
    pub(in crate::game::internal) live_costs: BTreeMap<u64, super::cost::LiveCost>,
}

/// Where card execution stands: the running ability, the resolution checkpoint, triggers waiting
/// to be admitted or ordered, and the Quick window. No derived fact reads it, so the runtime keeps
/// its version when it changes through `control_mut`.
#[derive(Clone, Debug, Default)]
pub(in crate::game) struct ExecutionControl {
    admission: Option<triggers::Admission>,
    entry_result: Option<CardEntry>,
    pub(in crate::game) checkpoint: Option<ExecutionId>,
    pending: Vec<triggers::PendingOccurrence>,
    pub(in crate::game::internal) question: Option<(super::DecisionView, Vec<u64>)>,
    next_pending: u64,
    pub(in crate::game::internal) active_source: Option<RuntimeAbilitySource>,
    pub(in crate::game::internal) quick: Option<quick::Question>,
    pub(in crate::game) quick_start: bool,
}

impl CardRuntime {
    fn quota_available(&self, instance: AbilityInstanceId, turn: TurnId, limit: LimitSpec) -> bool {
        self.quota_remaining(instance, turn, limit) > 0
    }

    fn quota_remaining(&self, instance: AbilityInstanceId, turn: TurnId, limit: LimitSpec) -> u64 {
        let used = self
            .quotas
            .get(&(instance, limit.consume_at))
            .filter(|(used_turn, _)| *used_turn == turn)
            .map_or(0, |(_, used)| *used);
        limit.maximum.0.saturating_sub(used)
    }

    fn consume_quota(
        &mut self,
        instance: AbilityInstanceId,
        turn: TurnId,
        limit: LimitSpec,
        policy: AbilityCostPolicy,
    ) -> Result<()> {
        if policy == AbilityCostPolicy::Normal && !self.quota_available(instance, turn, limit) {
            return Err(crate::EngineFailure::IllegalPlay(
                "ability quota exhausted".into(),
            ));
        }
        let entry = self
            .quotas
            .entry((instance, limit.consume_at))
            .or_insert((turn, 0));
        if entry.0 != turn {
            *entry = (turn, 0);
        }
        entry.1 = entry.1.saturating_add(1);
        Ok(())
    }

    pub(in crate::game::internal) fn terminate(&mut self) {
        self.banish_play.clear();
        self.phase_restrictions.clear();
        self.control.pending.clear();
        self.unadmitted.clear();
        self.control.admission = None;
        self.control.question = None;
        self.control.checkpoint = None;
        self.control.active_source = None;
        self.control.quick = None;
        self.control.quick_start = false;
    }

    pub(in crate::game) fn has_pending(&self) -> bool {
        !self.control.pending.is_empty()
            || !self.unadmitted.is_empty()
            || self.control.admission.is_some()
    }

    pub(in crate::game) fn requires_typed_play(&self) -> bool {
        !self.banish_play.is_empty()
            || !self.phase_restrictions.is_empty()
            || !self.other_costs.is_empty()
            || self.definitions.cards.values().any(|card| {
                !card.card().card_play_costs.is_empty()
                    || card.card().abilities.iter().any(|a| {
                        is_printed_quick(&a.node)
                            || card_play_rule(&a.node).is_some()
                            || static_declarations::contains(&a.node, Family::Cost)
                            || choice_rules::is_static(&a.node)
                    })
                    || card.card().abilities.iter().any(|ability| {
                        evolution::intrinsic(&ability.node)
                            || resource_entry::intrinsic(&ability.node)
                            || matches!(
                                ability.node.kind,
                                AbilityKind::Spell | AbilityKind::Triggered
                            )
                    })
            })
    }
    pub(in crate::game) const fn uses_selection(&self) -> bool {
        self.selected
    }

    pub(in crate::game) fn is_empty(&self) -> bool {
        // Active installed IR must never be omitted as an empty, saveable runtime.
        self.definitions.cards.is_empty()
            && !self.selected
            && self.other_costs.is_empty()
            && self.banish_play.is_empty()
    }

    fn is_loaded(&self, slot: Option<PrintingSlot>) -> bool {
        slot.is_some_and(|slot| self.definitions.is_loaded(slot))
    }

    pub(in crate::game) fn definitions(&self) -> &RuntimeCards {
        &self.definitions
    }
}

impl Game {
    /// Free the cache slots for the new admission revision so later scans can reuse its proofs.
    pub(in crate::game) fn forget_stale_page_proofs(&mut self) {
        let revision = self.card_runtime.definitions.revision();
        self.state.objects.forget_proofs_except(revision);
    }
}

pub(in crate::game) fn serialize_cards<S>(_: &CardRuntime, _: S) -> result::Result<S::Ok, S::Error>
where
    S: Serializer,
{
    Err(S::Error::custom(
        "loaded internal cards have no save format",
    ))
}

impl Game {
    pub(super) fn is_printing_loaded(&self, card: &str) -> bool {
        self.card_runtime
            .is_loaded(self.catalog.printing_slot(card))
    }

    pub(super) fn is_object_printing_loaded(&self, object: &super::super::Object) -> bool {
        self.card_runtime
            .is_loaded(self.object_printing_slot(object))
    }

    pub(super) fn has_printing_definition(&self, card: &str) -> bool {
        self.catalog
            .printing_slot(card)
            .is_some_and(|slot| self.card_runtime.definitions.has_definition(slot))
    }

    fn admission_slot(&self, card: &str) -> Result<PrintingSlot> {
        self.catalog
            .printing_slot(card)
            .ok_or_else(|| invalid("no slot for admitted printing"))
    }

    pub(in crate::game) fn observed_quotas(
        &self,
        perspective: Viewer,
        holder: &str,
    ) -> Result<Vec<AbilityQuota>> {
        use crate::game::player::observation::AbilityQuota;
        let object = self.object(holder)?;
        let turn = self.state.schedule.current()?;
        if !self.player_knows_object(perspective, holder) || !self.is_object_printing_loaded(object)
        {
            return Err(invalid("ability quota context unavailable"));
        }
        let abilities = self
            .internal_effective_abilities(holder)?
            .iter()
            .cloned()
            .filter_map(|ability| {
                let limit = ability
                    .node
                    .play
                    .as_ref()
                    .and_then(|play| play.limit)
                    .or_else(|| {
                        let trigger = ability.node.trigger.as_ref()?;
                        trigger.limit
                    })?;
                Some((ability, limit))
            })
            .collect::<Vec<_>>();
        if abilities.is_empty() {
            return Ok(vec![]);
        }
        let mut probe = self.clone();
        let mut result = vec![];
        for (ability, limit) in abilities {
            let source = probe.internal_effective_source(holder, &ability)?;
            let source_text = self
                .activation_text_source(holder, &ability, perspective)?
                .ok_or_else(|| invalid("unavailable quota provenance"))?;
            result.push(AbilityQuota {
                source: source_text,
                kind: ability.node.kind,
                maximum: limit.maximum.0,
                remaining: self
                    .card_runtime
                    .quota_remaining(source.instance, TurnId(turn), limit),
                consume_at: limit.consume_at,
            });
        }
        Ok(result)
    }

    /// Construct a game from the complete accepted selection and admit every current card.
    /// Provenance remains authority-only; loaded cards retain the existing save rejection.
    ///
    /// # Errors
    /// Rejects snapshot/source mismatches and any unsupported whole card without returning a game.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "Keep the owned selection API used by existing scenario fixtures."
    )]
    pub fn from_selected_effects(
        selected: SelectedEffects,
        setup: &serde_json::Value,
        facts: &serde_json::Value,
        random: &serde_json::Value,
        seed: &str,
    ) -> Result<Self> {
        selected.check_runtime()?;
        let mut game = Self::unopened(Arc::clone(&selected.catalogue), setup, random, seed)?;
        game.state.fixture_facts = facts.clone();
        if game.state.objects.values().any(|object| {
            game.catalog
                .rejected
                .get(&object.card)
                .is_some_and(|reasons| {
                    reasons
                        .iter()
                        .any(|reason| reason == "source_unresolved_issue")
                })
        }) {
            return Err(unsupported("a selected card has an unresolved ruling"));
        }
        game.card_runtime.selected = true;
        // Admission depends on the accepted definitions, not the initial position.
        game.card_runtime.definitions =
            selected.runtime_cards(|| game.prepare_current_cards(&selected))?;
        game.forget_stale_page_proofs();
        game.admit_evolution_resources()?;
        // Start Amulets are read from the admitted cards, so the opening waits for them.
        if setup["pregame"] == true {
            game.initialize_opening()?;
        }
        Ok(game)
    }

    fn prepare_current_cards(&mut self, selected: &SelectedEffects) -> Result<Arc<RuntimeCards>> {
        let mut definitions = RuntimeCards::default();
        // The caller verified the public candidates against these accepted copies.
        for (number, accepted) in selected.accepted() {
            self.register_current_printing(&mut definitions, number, accepted)?;
        }
        self.card_runtime.definitions = Arc::new(definitions);
        for (number, accepted) in selected.accepted() {
            self.load_accepted_card(number, accepted)?;
        }
        Ok(Arc::clone(&self.card_runtime.definitions))
    }

    fn register_current_printing(
        &self,
        definitions: &mut RuntimeCards,
        number: &str,
        accepted: &CandidateAdmission,
    ) -> Result<()> {
        let candidate = accepted.candidate();
        let card = if let Some(card) = definitions.representatives.get(&candidate.card_id) {
            Arc::clone(card)
        } else {
            let card = Arc::new(self.catalog.resolve_current(Arc::clone(candidate))?);
            definitions
                .representatives
                .insert(candidate.card_id.clone(), Arc::clone(&card));
            card
        };
        self.catalog.check_current_printing(number, &card)?;
        definitions.register_current(self.admission_slot(number)?, number, card);
        Ok(())
    }

    pub(in crate::game) fn prepare_strict_cards(
        &mut self,
        selected: &SelectedEffects,
        required: &BTreeSet<String>,
    ) -> Result<BTreeMap<String, AdmissionGapReason>> {
        let mut definitions = RuntimeCards::default();
        let mut failures = BTreeMap::new();
        for number in required {
            let Some(accepted) = selected.accepted().get(number) else {
                continue;
            };
            self.register_current_printing(&mut definitions, number, accepted)?;
        }
        self.card_runtime.selected = true;
        self.card_runtime.definitions = Arc::new(definitions);
        for number in required {
            if let Some(accepted) = selected.accepted().get(number) {
                match self.load_accepted_card(number, accepted) {
                    Ok(()) => {}
                    Err(crate::EngineFailure::Unsupported(_private)) => {
                        failures.insert(number.clone(), AdmissionGapReason::UnsupportedRuntime);
                    }
                    Err(error) => return Err(error),
                }
            }
        }
        self.forget_stale_page_proofs();
        Ok(failures)
    }

    pub(in crate::game) fn effect_source_face(
        &self,
        card: &str,
        face: Option<&str>,
    ) -> Result<Option<u64>> {
        let Some(face) = face else {
            return Ok(None);
        };
        let ordinal = self.printed_face_ordinal(card, &FaceId(face.into()))?;
        self.catalog.face(card, ordinal)?;
        Ok(Some(
            u64::try_from(ordinal).map_err(|_overflow| invalid("source face overflow"))?,
        ))
    }

    pub(super) fn printed_face_ordinal(&self, card: &str, face: &FaceId) -> Result<usize> {
        self.card_runtime
            .definitions
            .current
            .get(card)
            .map_or_else(|| face_ordinal(face), |current| current.ordinal(face))
    }

    fn printed_face_id(&self, card: &str, ordinal: usize) -> Result<FaceId> {
        self.card_runtime.definitions.current.get(card).map_or_else(
            || Ok(FaceId(ordinal.to_string())),
            |current| current.face(ordinal),
        )
    }

    fn check_card_source(
        &self,
        source: &SourceSpan,
        card: &str,
        face: &str,
        line: u64,
    ) -> Result<()> {
        if let Some(current) = self.card_runtime.definitions.current.get(card) {
            return current.check_source(source, face, line);
        }
        check_source(source, card, face, line)
    }

    fn check_nested_card_source(&self, source: &SourceSpan, parent: &SourceSpan) -> Result<()> {
        let line = u64::from(parent.line);
        // The enclosing ability was checked against the admitted printing before walking its body.
        if let Some(current) = self
            .card_runtime
            .definitions
            .representatives
            .get(&parent.card_id)
        {
            return current.check_source(source, &parent.face, line);
        }
        check_source(source, &parent.card_no, &parent.face, line)
    }

    /// Load one complete internal card against this game's exact catalogue.
    /// Candidate base faces map to ordinal zero without granting public qualification.
    ///
    /// # Errors
    /// Rejects unsupported abilities, play parameters or captures, foreign provenance,
    /// prototype abilities and duplicate registrations without changing the game.
    pub fn load_internal_card(
        &mut self,
        card_no: &str,
        card: &WellFormedCardProgram,
    ) -> Result<()> {
        let admitted = admission::compile_card(self, card_no, card)?;
        let slot = self.admission_slot(card_no)?;
        Arc::make_mut(&mut self.card_runtime.definitions).register_admitted(
            slot,
            card_no,
            Arc::new(admitted),
        );
        self.forget_stale_page_proofs();
        Ok(())
    }

    fn load_accepted_card(&mut self, card_no: &str, accepted: &CandidateAdmission) -> Result<()> {
        let admitted = admission::admit_candidate(self, card_no, accepted)?;
        let slot = self.admission_slot(card_no)?;
        Arc::make_mut(&mut self.card_runtime.definitions)
            .register_admitted(slot, card_no, admitted);
        Ok(())
    }

    /// `shared` must own `card`; it supplies the outcomes that depend on the program alone.
    pub(in crate::game::internal) fn check_internal_card(
        &self,
        card_no: &str,
        card: &WellFormedCardProgram,
        shared: Option<&CandidateAdmission>,
    ) -> Result<()> {
        if shared.is_some_and(|owner| !ptr::eq(&raw const owner.candidate().program, card)) {
            return Err(invalid("shared admission belongs to another candidate"));
        }
        let base_print = self.catalog.face(card_no, 0)?;
        let base_face = self.printed_face_id(card_no, 0)?;
        check_base_face(base_print, follower_capable_face(card, &base_face.0))?;
        costs::check(self, card_no, card)?;
        optional::check_card(card)?;
        material::check_card(card)?;
        if self.card_runtime.definitions.cards.contains_key(card_no)
            || self.typed.is_some()
            || !self.prepared.is_empty()
            || self.card_runtime.control.checkpoint.is_some()
            || self.card_runtime.has_pending()
            || self.card_runtime.control.quick.is_some()
        {
            return Err(invalid("duplicate card or busy internal card loader"));
        }
        match self.card_runtime.definitions.current.get(card_no) {
            Some(current) if card != &current.candidate.program => {
                return Err(invalid("card differs from accepted current selection"));
            }
            None => self.catalog.require_fixture_card(card_no)?,
            _ => {}
        }
        let mut origins = BTreeSet::new();
        let mut spell_face = None;
        for (index, located) in card.card().abilities.iter().enumerate() {
            let ability = &located.node;
            check_header(ability)?;
            let (face, line) = printed_origin(&ability.source.origin)?;
            let ordinal = self.printed_face_ordinal(card_no, face)?;
            if ability.kind == AbilityKind::Spell
                && (ordinal != 0 || spell_face.replace(ordinal).is_some())
            {
                return Err(unsupported("one base Printed Spell per card"));
            }
            let declaration = printed_keywords::card_declaration(ability);
            keywords::check_card_coordinate(&mut origins, ordinal, &card.card().abilities, index)?;
            let printed = self.catalog.face(card_no, ordinal)?;
            let pilot = follower_capable_face(card, &face.0);
            check_ability_face(ability, printed, pilot)?;
            if ability.kind == AbilityKind::Spell {
                play::check_spell(ability, printed)?;
            }
            self.check_card_source(&located.source, card_no, &face.0, line.0)?;
            if let Some(keyword) = declaration {
                keywords::check(self, card_no, located, printed, keyword, pilot)?;
                continue;
            }
            if card_permission(ability) {
                quick::check_spell_face(self, card_no, card.card(), ordinal, base_print, located)?;
                continue;
            }
            if play_restrictions::check(located, ordinal)? {
                continue;
            }
            if check_static(self, located)? {
                continue;
            }
            if is_printed_quick(ability) && ordinal != 0 {
                return Err(unsupported("Quick special face"));
            }
            if evolution::intrinsic(ability) {
                evolution::check(self, located)?;
                continue;
            }
            if resource_entry::intrinsic(ability) {
                resource_entry::check(located)?;
                if !resource_entry::advance(ability) {
                    continue;
                }
            }
            if matches!(ability.kind, AbilityKind::Activated | AbilityKind::Spell) {
                check_costs(ability, &located.source)?;
            }
            let body = ability
                .body
                .as_ref()
                .ok_or_else(|| invalid("missing body"))?;
            let x = super::tokens::paid_x(ability);
            check_nodes_with_x(self, &body.steps, &located.source, &ability.source, x)?;
            // Neither check receives the game, so one outcome serves every printing.
            let program_only = || {
                admission::check_card_with_x(
                    body,
                    &located.source,
                    &ability.source,
                    ability.trigger.as_ref(),
                    x,
                )?;
                play::check(ability, &located.source)
            };
            CandidateAdmission::ability_of(shared, index, program_only)?;
        }
        Ok(())
    }

    /// Activate one unambiguous effective definition at the active player's main timing.
    /// Holder generation, origin, instance and execution are derived by authority.
    ///
    /// # Errors
    /// Rejects stale timing, foreign definitions, unhandled interventions or execution
    /// failures atomically, including identities, random state, observations and facts.
    pub fn activate_internal_card(
        &mut self,
        holder: &str,
        definition: AbilityId,
        actor: PlayerId,
    ) -> Result<CardPlay> {
        self.activate_internal_entry(
            holder,
            &ActivationKey::Definition(definition),
            actor,
            &mut false,
        )
    }

    /// Allocate cached authority identities for effective activated definitions.
    ///
    /// # Errors
    /// Rejects an unloaded holder or unavailable text-provider definition.
    pub fn internal_activated_sources(
        &mut self,
        holder: &str,
    ) -> Result<Vec<RuntimeAbilitySource>> {
        self.internal_effective_abilities(holder)?
            .iter()
            .filter(|ability| ability.node.kind == AbilityKind::Activated)
            .map(|ability| self.internal_effective_source(holder, ability))
            .collect()
    }

    /// Activate a specific effective instance, including one of several equipment providers.
    ///
    /// # Errors
    /// Rejects stale instances, controller or timing and restores the whole attempt on failure.
    pub fn activate_internal_card_instance(
        &mut self,
        holder: &str,
        instance: AbilityInstanceId,
        actor: PlayerId,
    ) -> Result<CardPlay> {
        self.activate_internal_entry(
            holder,
            &ActivationKey::Instance(instance),
            actor,
            &mut false,
        )
    }

    fn activate_internal_entry(
        &mut self,
        holder: &str,
        key: &ActivationKey,
        actor: PlayerId,
        declared: &mut bool,
    ) -> Result<CardPlay> {
        if self.card_runtime.control.quick.is_some() {
            return Err(invalid("Quick requires its authority question"));
        }
        let before = self.clone();
        let result =
            self.activate_loaded_card(holder, key, actor, &before.published_knowledge(), declared);
        self.finish_card_attempt(before, result)
    }

    /// Inspect the authority's explicit next stage without advancing the turn.
    #[must_use]
    pub fn internal_card_stage(&self) -> Option<ResumeStage> {
        if self.card_runtime.control.checkpoint.is_some() {
            Some(ResumeStage::CheckTiming)
        } else if self.card_runtime.has_pending() {
            Some(ResumeStage::Pending)
        } else {
            None
        }
    }

    /// Finish the pending check timing, preserving the active player's main stage.
    ///
    /// # Errors
    /// Rejects missing stages and restores the complete authority on a failed check.
    pub fn resume_internal_card(&mut self) -> Result<Step> {
        if self.card_runtime.control.checkpoint.is_none() || self.typed.is_some() {
            return Err(invalid("no internal card check timing"));
        }
        let before = self.clone();
        self.emitted.clear();
        let result = self.checks();
        if result.is_err() {
            *self = before;
        }
        result?;
        self.card_runtime.control_mut().checkpoint = None;
        if self.state.game.is_some() {
            self.card_runtime.control_mut().pending.clear();
            self.card_runtime.control_mut().question = None;
        }
        Ok(Step {
            outcome: "resolved".into(),
            events: take(&mut self.emitted),
        })
    }

    fn activate_loaded_card(
        &mut self,
        holder: &str,
        key: &ActivationKey,
        actor: PlayerId,
        published: &PublishedKnowledge,
        declared: &mut bool,
    ) -> Result<CardPlay> {
        let query = match key {
            ActivationKey::Definition(definition) => format!("activate ability {}", definition.0),
            ActivationKey::Instance(instance) => {
                format!("activate ability instance {}", instance.0)
            }
            ActivationKey::Effective { definition, .. } => {
                format!("activate ability {}", definition.0)
            }
        };
        self.require_internal_abilities(holder, &query)?;
        let mut selected = None;
        for candidate in self
            .internal_effective_abilities(holder)?
            .iter()
            .filter(|candidate| candidate.node.kind == AbilityKind::Activated)
            .cloned()
        {
            if matches!(key, ActivationKey::Definition(definition) if candidate.node.id != *definition)
            {
                continue;
            }
            if matches!(key, ActivationKey::Effective { definition, grant } if candidate.node.id != *definition || candidate.grant.as_ref() != grant.as_deref())
            {
                continue;
            }
            let source = self.internal_effective_source(holder, &candidate)?;
            if matches!(key, ActivationKey::Instance(instance) if source.instance != *instance) {
                continue;
            }
            if selected.replace((candidate, source)).is_some() {
                return Err(invalid(
                    "ambiguous effective definition requires an ability instance",
                ));
            }
        }
        let (ability, source) =
            selected.ok_or_else(|| invalid("ability is not effective for this holder"))?;
        let mut execution = self.prepare_effective_activation(holder, ability, actor, source)?;
        *declared = true;
        self.internal_run(&mut execution, published)?;
        self.card_play_result(execution)
    }

    fn prepare_effective_activation(
        &mut self,
        holder: &str,
        ability: super::grant::EffectiveAbility,
        actor: PlayerId,
        source: RuntimeAbilitySource,
    ) -> Result<Execution> {
        let context =
            self.check_internal_activation(holder, &ability, actor, Some(source.instance))?;
        self.prepare_activated_execution(ability.definition, context, source, false)
    }

    pub(in crate::game) fn check_internal_resources(&self) -> Result<()> {
        for holder in self.card_runtime.resources.keys() {
            self.internal_evolution_resource(holder)?;
        }
        Ok(())
    }

    pub(super) fn internal_pay_pp(
        &mut self,
        actor: PlayerId,
        amount: Int,
        execution: &mut Execution,
    ) -> Result<Quantity> {
        if amount.0 < 0 {
            return Err(invalid("negative PP payment"));
        }
        let cause = execution.frame().cause;
        let seat = seat_name(actor)?;
        let current = self.player(seat)?.pp.current().unwrap_or_default();
        if current < amount.0 {
            return Err(crate::EngineFailure::IllegalPlay(
                "insufficient PP for whole-card payment".into(),
            ));
        }
        let remaining = current
            .checked_sub(amount.0)
            .ok_or_else(|| invalid("PP payment overflow"))?;
        self.player_mut(seat)?.pp.set_current(remaining);
        self.record_player_resource(seat, "pp", current, remaining, &cause);
        processing::record_pp_payment(execution, actor, amount);
        Ok(Quantity {
            amount,
            unit: QuantityUnit::Pp,
        })
    }

    pub(super) fn internal_use_prerequisite(
        &self,
        execution: &Execution,
        costs: &CostSpec,
    ) -> Result<()> {
        if let Some(predicate) = qualification(costs)?
            && !execution.boolean(self, predicate)?.0
        {
            return Err(crate::EngineFailure::IllegalPlay(
                "card-text use prerequisite is false".into(),
            ));
        }
        Ok(())
    }

    fn internal_card_pp_amount(
        &self,
        execution: &Execution,
        card_cost: bool,
        printed: Int,
    ) -> Result<Int> {
        if card_cost {
            self.internal_card_play_cost(execution).map(Int)
        } else {
            Ok(printed)
        }
    }

    /// Moves the paying source itself and requires exactly that object to arrive.
    fn internal_source_move_payment(
        &mut self,
        execution: &mut Execution,
        instruction: &Instruction,
        objects: &Selector,
        movement: &MoveSpec,
        reason: MoveReason,
    ) -> Result<ObjectRef> {
        let original = execution.object(self, &ObjectOperand::SourceHolder {})?;
        let holder = Selector::Objects {
            objects: vec![ObjectOperand::SourceHolder {}],
        };
        // The hand selector only names the private source; move that object directly.
        let objects = if hand_payment::source_to_ex(&instruction.action) {
            self.internal_hand_source(execution)?;
            &holder
        } else {
            objects
        };
        self.internal_move(execution, instruction, objects, Some((movement, reason)))?;
        if !matches!(execution.receipts.get(&instruction.receipt),
            Some(InstructionOutcome::Move(outcome)) if matches!(outcome.moved.as_slice(), [member]
                if member.before == original && member.after.is_some()))
        {
            return Err(crate::EngineFailure::IllegalPlay(
                "incomplete movement cost".into(),
            ));
        }
        Ok(original)
    }

    /// Only disposable payment authorities may turn an illegal play into a failed proof.
    pub(super) fn internal_payment_probe(
        &mut self,
        execution: &mut Execution,
        costs: &CostSpec,
        card_cost: bool,
    ) -> Result<bool> {
        match self.internal_card_payment(execution, costs, card_cost, None) {
            Ok(()) => Ok(true),
            Err(crate::EngineFailure::IllegalPlay(_)) => Ok(false),
            Err(error) => Err(error),
        }
    }

    fn check_payment_source_zone(&self, execution: &Execution, action: &Action) -> Result<()> {
        if material::source_field_cost(action)
            && !material::source_cost_zone(action, &self.object(&execution.context.source)?.zone)
        {
            return Err(crate::EngineFailure::IllegalPlay(
                "source cost requires the field".into(),
            ));
        }
        Ok(())
    }

    fn skip_turn_payment(
        &mut self,
        execution: &mut Execution,
        instruction: &Instruction,
    ) -> Result<Quantity> {
        self.internal_schedule_turn(execution, instruction)?;
        Ok(Quantity {
            amount: Int(1),
            unit: QuantityUnit::Times,
        })
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Cost actions share one dispatch for successful quantities and frozen materials."
    )]
    fn internal_payment_step(
        &mut self,
        execution: &mut Execution,
        step: &CostStep,
        card_cost: bool,
    ) -> Result<(Quantity, Vec<ObjectRef>, Vec<Characteristics>)> {
        self.check_keyword_cost(execution, step)?;
        self.check_payment_source_zone(execution, &step.instruction.action)?;
        let paid = match &step.instruction.action {
            Action::ScheduleTurn {
                operation: TurnOperation::SkipNext {},
                ..
            } => (
                self.skip_turn_payment(execution, &step.instruction)?,
                Vec::new(),
                Vec::new(),
            ),
            Action::Counter { .. } => (
                self.internal_counter(execution, &step.instruction, true)?,
                Vec::new(),
                Vec::new(),
            ),
            action if shuffle::payment(action) => {
                self.internal_shuffle(execution, &step.instruction)?;
                (
                    Quantity {
                        amount: Int(1),
                        unit: QuantityUnit::Times,
                    },
                    Vec::new(),
                    Vec::new(),
                )
            }
            Action::Fusion { .. } => self.internal_fusion_payment(execution, &step.instruction)?,
            Action::Discard { .. } => {
                let (quantity, subjects) =
                    self.internal_hand_cost_payment(execution, &step.instruction)?;
                (quantity, subjects, vec![])
            }
            action if reveal_cost::selected(execution, action) => {
                self.internal_hand_material_cost_payment(execution, &step.instruction)?
            }
            action @ Action::Resource {
                amount: Expr::Literal(amount),
                ..
            } if super::resource::maximum_pp_cost(action) => (
                self.internal_pay_maximum_pp(execution, *amount)?,
                Vec::new(),
                Vec::new(),
            ),
            Action::Resource {
                player,
                resource: Resource::PpCurrent,
                operation: ResourceOperation::Pay,
                amount,
            } => {
                let payer = execution.player(self, player)?;
                let amount = execution.integer(self, amount)?;
                let amount = self.internal_card_pp_amount(execution, card_cost, amount)?;
                (
                    self.internal_pay_pp(payer, amount, execution)?,
                    Vec::new(),
                    Vec::new(),
                )
            }
            Action::FlipUp { objects, .. }
            | Action::FlipDown { objects }
            | Action::Posture { objects, .. }
            | Action::Banish { objects }
            | Action::Move {
                objects: objects @ Selector::Bound { .. },
                ..
            } => self.internal_material_payment(execution, &step.instruction, objects)?,
            Action::Move {
                objects,
                movement,
                reason,
            } => {
                let original = self.internal_source_move_payment(
                    execution,
                    &step.instruction,
                    objects,
                    movement,
                    *reason,
                )?;
                (
                    Quantity {
                        amount: Int(1),
                        unit: QuantityUnit::Cards,
                    },
                    vec![original],
                    vec![],
                )
            }
            Action::Life {
                player: PlayerRef::Controller {},
                change:
                    NumericChange::Add {
                        amount: Expr::Literal(Int(delta)),
                    },
            } if *delta <= 0 => (
                self.internal_pay_life(execution, &step.instruction, *delta)?,
                Vec::new(),
                Vec::new(),
            ),
            _ => return Err(unsupported("whole-card cost step")),
        };
        self.finish_keyword_payment(execution, step)?;
        Ok(paid)
    }

    pub(super) fn internal_card_payment(
        &mut self,
        execution: &mut Execution,
        costs: &CostSpec,
        card_cost: bool,
        purpose: Option<CostPaymentPurpose>,
    ) -> Result<()> {
        let CostSpec::Ordered { steps } = costs else {
            return Err(unsupported("whole-card cost alternatives"));
        };
        self.internal_use_prerequisite(execution, costs)?;
        self.check_hand_material_cost_entry(execution, costs)?;
        let mut captured = Vec::new();
        let pp_start = execution.pp_payments.len();
        for step in steps {
            let actor = purpose
                .map(|_| execution.player(self, &step.instruction.actor))
                .transpose()?;
            let (quantity, subjects, characters) =
                self.internal_payment_step(execution, step, card_cost)?;
            if let Some(actor) = actor {
                captured.push(CostStepPayment {
                    actor,
                    instruction: step.instruction.clone(),
                    quantity,
                    subjects: subjects.clone(),
                    characters: characters.clone(),
                });
            }
            if !matches!(step.instruction.action, Action::Discard { .. }) {
                execution.receipts.insert(
                    step.instruction.receipt,
                    InstructionOutcome::Payment {
                        quantity,
                        subjects,
                        characters,
                    },
                );
            }
        }
        if let Some(purpose) = purpose {
            processing::record_cost_spec_payment(execution, purpose, captured, pp_start);
        }
        Ok(())
    }
}

fn follower_capable_face(card: &WellFormedCardProgram, face: &str) -> bool {
    card.card().abilities.iter().any(|located| {
        let ability = &located.node;
        matches!(&ability.source.origin, AbilityOrigin::Printed { face: origin, .. } if origin.0 == face)
            && (ability.declarations.iter().any(|effect| matches!(
                kind_patch::projection(effect),
                Some((CardKind::Follower, _))
            )) || ability.body.as_ref().is_some_and(|body| body.steps.iter().any(|step| {
                matches!(&step.node, Node::Instruction { instruction }
                    if matches!(instruction.action, Action::BoxPilot { .. })
                        && super::numeric::pilot::check_action(&instruction.action).is_ok())
            })))
    })
}

fn check_base_face(printed: &serde_json::Value, pilot: bool) -> Result<()> {
    check_printed_face(printed, pilot)?;
    if matches!(
        printed["card_type"].as_str(),
        Some(
            "フォロワー"
                | "スペル"
                | "スペル・トークン"
                | "スペル・アドバンス"
                | "アミュレット"
                | "アミュレット・トークン"
        )
    ) {
        super::cost::printed_play_cost(&printed["cost"])?;
    }
    Ok(())
}

fn check_ability_face(ability: &Ability, printed: &serde_json::Value, pilot: bool) -> Result<()> {
    check_printed_face(printed, pilot)?;
    if printed["card_type"] == TREASURE && ability.active_zones != [ZoneKind::Ex] {
        return Err(unsupported("treasure abilities require EX"));
    }
    if printed_activation(ability)
        && !printed["card_type"]
            .as_str()
            .is_some_and(|kind| quick_activation_type(kind, &ability.active_zones))
    {
        return Err(unsupported("Quick activation on this printed face or zone"));
    }
    if printed_activation(ability)
        && printed["card_type"] == "フォロワー・エボルヴ"
        && ability.play.as_ref().is_some_and(|play| {
            matches!(&play.costs, CostSpec::Ordered { steps }
                if steps.iter().any(|step| matches!(step.instruction.action,
                    Action::Move { .. } | Action::Banish { .. })
                    && !material::uses_parameter(&step.instruction.action,play)))
        })
    {
        return Err(unsupported("evolved Quick source departure cost"));
    }
    if ability.kind == AbilityKind::Activated
        && !printed["card_type"]
            .as_str()
            .is_some_and(|kind| activation_type(kind, &ability.active_zones))
    {
        return Err(unsupported(
            "activated printed face is not supported in its active zone",
        ));
    }
    Ok(())
}

fn check_printed_face(printed: &serde_json::Value, pilot: bool) -> Result<()> {
    if printed["cost"].is_null() {
        return Err(unsupported("missing printed card cost"));
    }
    if matches!(
        printed["card_type"].as_str(),
        Some("アミュレット" | "アミュレット・トークン")
    ) && !pilot
        && (printed["power"] != "-" || printed["hp"] != "-")
    {
        return Err(unsupported("amulet with printed combat statistics"));
    }
    Ok(())
}

pub(super) fn quick_activation_type(kind: &str, zones: &[ZoneKind]) -> bool {
    kind == "フォロワー"
        || (zones == [ZoneKind::Field]
            && matches!(
                kind,
                "アミュレット" | "フォロワー・エボルヴ" | "フォロワー・トークン"
            ))
}

// Evolved forms carry their own printed definitions.
pub(super) fn activation_type(kind: &str, zones: &[ZoneKind]) -> bool {
    match zones {
        [ZoneKind::Field] => matches!(
            kind,
            "フォロワー"
                | "フォロワー・アドバンス"
                | "フォロワー・エボルヴ"
                | "フォロワー・トークン"
                | "アミュレット"
                | "アミュレット・トークン"
        ),
        [ZoneKind::Hand | ZoneKind::Cemetery] => {
            matches!(kind, "フォロワー" | "スペル" | "アミュレット")
        }
        // Any card that can wait in EX may carry an ability active there.
        [ZoneKind::Ex] => matches!(
            kind,
            "フォロワー"
                | "スペル"
                | "アミュレット"
                | "フォロワー・トークン"
                | "クレスト・トークン"
                | TREASURE
                | "スペル・トークン"
                | "アミュレット・トークン"
        ),
        _ => false,
    }
}

fn check_static(game: &Game, located: &Located<Ability>) -> Result<bool> {
    let ability = &located.node;
    if let Some((_player, population, condition)) = spell_chain::projection(ability) {
        super::spell_chain::check_population(population)?;
        super::ordering::check_condition(condition, &located.source)?;
        return Ok(true);
    }
    if let Some((objects, condition)) = battle_damage_basis::projection(ability) {
        selection::field_selector(objects)?;
        super::ordering::check_condition(condition, &located.source)?;
        return Ok(true);
    }
    if ir_dice::rerolls(ability).is_some()
        || evolution_limits::is_static(ability)
        || choice_rules::is_static(ability)
        || counter_caps::projection(ability).is_some()
        || draw_restrictions::projection(ability).is_some()
    {
        return Ok(true);
    }
    if names::name(ability).is_some() {
        return Ok(true);
    }
    if static_declarations::is_static(ability) {
        for effect in &ability.declarations {
            let declaration = from_ref(effect);
            match static_declarations::family(effect) {
                Some(Family::Kind) => super::kind_change::check_static(located, declaration)?,
                Some(Family::Grant) => static_keywords::check(located, declaration)?,
                Some(Family::Prevention) => prevention::check(located, declaration)?,
                Some(Family::Cost) => other_costs::check(located, declaration)?,
                Some(Family::MoveReplacement) => move_replacement::check(located, declaration)?,
                Some(Family::TargetPriority) => target_priority::check(located, declaration)?,
                Some(Family::EntryPosture) => entry_posture::check(located, declaration)?,
                Some(Family::TriggerMultiplicity) => {
                    trigger_multiplicity::check(located, declaration)?;
                }
                None => return Err(unsupported("static declaration provider")),
            }
        }
        check_static_granted_definitions(game, located)?;
        return Ok(true);
    }
    if holder_removal::is_mixed_static(ability) {
        for effect in &ability.declarations {
            let mut single = located.clone();
            let mut declaration = effect.clone();
            if let Effect::Replacement { condition, .. } = &mut declaration {
                // Field-only admission can reuse the holder's public-posture proof.
                *condition = super::source::mask_holder_posture(condition);
            }
            single.node.declarations = vec![declaration];
            if holder_removal::is_static(&single.node) {
                removal_restrictions::check(&single)?;
            } else {
                prevention::check(&single, &single.node.declarations)?;
            }
        }
        return Ok(true);
    }
    if holder_removal::is_static(ability) {
        removal_restrictions::check(located)?;
        return Ok(true);
    }
    if stand_restrictions::is_static(ability) {
        super::posture::check_static(located)?;
        return Ok(true);
    }
    if victory::is_static(ability) {
        super::victory::check_static(located)?;
        return Ok(true);
    }
    if trigger_permission::is_static(ability) {
        trigger_restrictions::check(located)?;
        return Ok(true);
    }
    if attack_restrictions::is_static(ability) {
        attack_restrictions::check(located)?;
        return Ok(true);
    }
    Ok(false)
}

pub(super) fn check_header(ability: &Ability) -> Result<()> {
    if battle_damage_basis::projection(ability).is_some()
        || spell_chain::projection(ability).is_some()
        || ir_dice::rerolls(ability).is_some()
        || names::name(ability).is_some()
        || evolution_limits::is_static(ability)
        || choice_rules::is_static(ability)
        || counter_caps::projection(ability).is_some()
        || draw_restrictions::projection(ability).is_some()
        || holder_removal::is_static(ability)
        || holder_removal::is_mixed_static(ability)
        || static_declarations::is_static(ability)
        || victory::is_static(ability)
        || trigger_permission::is_static(ability)
        || stand_restrictions::is_static(ability)
        || attack_restrictions::is_static(ability)
        || card_permission(ability)
        || printed_keywords::card_declaration(ability).is_some()
        || card_play_rule(ability).is_some()
    {
        return Ok(());
    }
    let zones = if ability.kind == AbilityKind::Spell {
        ZoneKind::Resolution
    } else {
        ZoneKind::Field
    };
    let zone_activation = ability.kind == AbilityKind::Activated
        && matches!(
            ability.active_zones.as_slice(),
            [ZoneKind::Ex | ZoneKind::Hand | ZoneKind::Cemetery]
        )
        && (matches!(ability.source.origin, AbilityOrigin::Printed { .. })
            || is_printed_quick(ability));
    let nonfield_trigger = triggers::phase_in_zone(ability, ZoneKind::Ex)
        || triggers::phase_in_zone(ability, ZoneKind::Cemetery)
        || triggers::ex_self_entry(ability)
        || triggers::ex_entry(ability)
        || triggers::ex_evolution(ability);
    let played_trigger = filter(ability).is_some()
        || fusion_events::filter(ability).is_some()
        || fusion_events::material_filter(ability).is_some();
    let hand_trigger = triggers::hand_discard(ability)
        || triggers::hand_banish(ability)
        || triggers::hand_reveal_header(ability)?;
    let cemetery_entry_trigger =
        triggers::cemetery_entry(ability) || triggers::cemetery_discard(ability);
    let equipment_trigger = triggers::equipment_header(ability)?;
    if (ability.active_zones != [zones]
        && !zone_activation
        && !nonfield_trigger
        && !played_trigger
        && !hand_trigger
        && !cemetery_entry_trigger
        && !equipment_trigger)
        || ability.source.holder != (ObjectOperand::SourceHolder {})
        || ability.source.controller != (PlayerRef::Controller {})
        || (!ability.event_captures.is_empty() && !evolution_capture_header(ability))
        || !ability.declarations.is_empty()
    {
        return Err(unsupported("whole-card ability header"));
    }
    if evolution::intrinsic(ability) || resource_entry::intrinsic(ability) {
        return Ok(());
    }
    if ability.kind == AbilityKind::Triggered {
        return triggers::check_header(ability);
    }
    if !matches!(ability.kind, AbilityKind::Activated | AbilityKind::Spell)
        || ability.trigger.is_some()
        || !(matches!(ability.source.origin, AbilityOrigin::Printed { .. })
            || (ability.kind == AbilityKind::Activated && is_printed_quick(ability)))
    {
        return Err(unsupported("whole-card ability kind or origin"));
    }
    if ability.play.is_none() {
        return Err(unsupported("missing whole-card PlaySpec"));
    }
    let fusion_cost = ability.play.as_ref().is_some_and(|play| matches!(&play.costs,
        CostSpec::Ordered { steps } if steps.iter().any(|step| matches!(step.instruction.action, Action::Fusion { .. }))));
    if (fusion_cost || ability.qualification == AbilityQualification::Fusion)
        && !fusion::check_header(ability)
    {
        return Err(unsupported("Fusion activation header"));
    }
    Ok(())
}

fn qualification(costs: &CostSpec) -> Result<Option<&Expr<Bool>>> {
    let CostSpec::Ordered { steps } = costs else {
        return Err(unsupported("whole-card cost alternatives"));
    };
    let mut predicate = None;
    for (index, step) in steps.iter().enumerate() {
        if let Some(guard) = &step.instruction.precondition {
            if index != 0
                || guard.kind != PreconditionKind::CardTextPrerequisite
                || guard.protects != step.instruction.id
                || guard.reason != (PreconditionReason::CardText {})
            {
                return Err(unsupported("whole-card use prerequisite"));
            }
            predicate = Some(&guard.predicate);
        }
    }
    Ok(predicate)
}

fn check_costs(ability: &Ability, source: &SourceSpan) -> Result<()> {
    let play = ability
        .play
        .as_ref()
        .ok_or_else(|| invalid("missing play"))?;
    check_payment(play, &ability.source, is_printed_quick(ability), source)
}

pub(super) fn check_payment(
    play: &PlaySpec,
    origin: &AbilitySource,
    quick: bool,
    source: &SourceSpan,
) -> Result<()> {
    let CostSpec::Ordered { steps } = &play.costs else {
        return Err(unsupported("whole-card cost alternatives"));
    };
    if let Some(predicate) = qualification(&play.costs)? {
        super::ordering::check_condition(predicate, source)?;
    }
    if quick
        && steps.iter().rev().skip(1).any(|step| {
            matches!(
                step.instruction.action,
                Action::Move { .. }
                    | Action::Banish {
                        objects: Selector::Objects { .. }
                    }
            ) || hand_payment::source_discard(&step.instruction.action)
        })
    {
        return Err(unsupported("Quick source movement must finish payment"));
    }
    let discards = steps
        .iter()
        .filter(|step| {
            matches!(
                step.instruction.action,
                Action::Discard {
                    mode: DiscardMode::Chosen { .. },
                    ..
                }
            )
        })
        .count();
    if discards > 1 || (discards > 0 && quick) {
        return Err(unsupported("one non-Quick hand cost group"));
    }
    for step in steps {
        let instruction = &step.instruction;
        if step.materials.is_some()
            || instruction.context != InstructionContext::Cost
            || instruction.source != *origin
            || instruction.actor != (PlayerRef::Controller {})
        {
            return Err(unsupported("whole-card cost metadata or source"));
        }
        let supported = match &instruction.action {
            Action::Life {
                player: PlayerRef::Controller {},
                change:
                    NumericChange::Add {
                        amount: Expr::Literal(Int(amount)),
                    },
            } => *amount <= 0 && amount.checked_neg().is_some(),
            Action::Resource {
                player: PlayerRef::Controller {},
                resource: Resource::PpCurrent,
                operation: ResourceOperation::Pay,
                amount,
            } => x_pp::cost_amount(amount),
            Action::Posture {
                objects: Selector::Objects { objects },
                posture: Posture::Acted,
            }
            | Action::Banish {
                objects: Selector::Objects { objects },
            } => objects == &[ObjectOperand::SourceHolder {}],
            Action::Move {
                objects: Selector::Objects { objects },
                movement,
                reason: MoveReason::Put,
            } => objects == &[ObjectOperand::SourceHolder {}] && material::source_put(movement),
            action if super::movement::own_deck_top_banish(action).is_some() => !quick,
            action if reveal_payment::selected(action, &play.parameters) => !quick,
            Action::ScheduleTurn {
                player: PlayerRef::Controller {},
                operation: TurnOperation::SkipNext {},
                ..
            } => true,
            Action::Counter { .. } => super::counters::check_cost(&instruction.action, play),
            Action::Discard { .. } => hand_payment::check_cost(&instruction.action),
            Action::Fusion { .. } => fusion::check_cost(&instruction.action),
            action if shuffle::payment(action) => !quick,
            action if hand_payment::source_to_ex(action) => true,
            action => material::check_cost(action, play),
        };
        if !supported {
            return Err(unsupported("whole-card cost step"));
        }
    }
    Ok(())
}

fn check_source(source: &SourceSpan, card: &str, face: &str, line: u64) -> Result<()> {
    if source.card_no != card
        || source.card_id != card
        || source.face != face
        || u64::from(source.line) != line
        || !((source.owner == "card" && source.field == "text")
            || (face == "base"
                && source.field == "effect"
                && source.fragment.is_some()
                && serde_json::from_str::<serde_json::Value>(&source.owner).is_ok_and(|owner| {
                    owner["kind"] == "face_revision" && owner["revision_id"].is_string()
                })))
    {
        return Err(invalid("card source mapping mismatch"));
    }
    Ok(())
}

pub(in crate::game::internal) fn printed_origin(origin: &AbilityOrigin) -> Result<(&FaceId, &Nat)> {
    match origin {
        AbilityOrigin::Printed { face, line } => Ok((face, line)),
        AbilityOrigin::Keyword {
            keyword:
                KeywordId::Fanfare
                | KeywordId::Lastword
                | KeywordId::OnAttack
                | KeywordId::OnEvolve
                | KeywordId::OnSuperEvolve
                | KeywordId::Evolution
                | KeywordId::AdvanceActivate
                | KeywordId::Meal
                | KeywordId::OnRace
                | KeywordId::Ride
                | KeywordId::OnDriveGain
                | KeywordId::Quick
                | KeywordId::Ward
                | KeywordId::Aura
                | KeywordId::Storm
                | KeywordId::Rush
                | KeywordId::Bane
                | KeywordId::Drain
                | KeywordId::Intimidate
                | KeywordId::Assail
                | KeywordId::SingleDrive
                | KeywordId::TwinDrive
                | KeywordId::Stack
                | KeywordId::StartAmulet
                | KeywordId::FinalLimitBreakPossible,
            origin,
        } => {
            if let AbilityOrigin::Printed { face, line } = origin.as_ref() {
                Ok((face, line))
            } else {
                Err(unsupported("nested fanfare origin"))
            }
        }
        _ => Err(unsupported("non-printed card ability")),
    }
}

fn face_ordinal(face: &FaceId) -> Result<usize> {
    if face.0 == "base" {
        return Ok(0);
    }
    let ordinal = face.0.parse::<usize>().map_err(invalid)?;
    if face.0 != ordinal.to_string() {
        return Err(invalid("invalid printed face ordinal"));
    }
    Ok(ordinal)
}

fn check_nested_nodes(
    game: &Game,
    control: &Control,
    source: &SourceSpan,
    origin: &AbilitySource,
    x: Option<PaidX>,
) -> Result<()> {
    match control {
        Control::EachPlayer { stages, .. } => {
            super::tokens::check_each(control)?;
            for stage in stages {
                check_nodes(game, &stage.body.steps, source, origin)?;
            }
        }
        Control::Repeat { .. } => {
            let body = if let Some((body, _)) = ir_dice::repeat(control) {
                body
            } else {
                ir_repeated_moves::projection(control)
                    .ok_or_else(|| unsupported("repeat"))?
                    .body
            };
            check_nodes_with_x(game, &body.steps, source, origin, x)?;
        }
        control @ Control::Simultaneous { batch, .. } => {
            if mixed_ex::projection(control).is_none() {
                return Err(unsupported("mixed EX whole-card batch"));
            }
            for member in &batch.members {
                check_node_source(game, &member.source, source)?;
                check_instruction(game, &member.node, source, origin, x)?;
            }
        }
        Control::Sequence { body } => check_nodes_with_x(game, &body.steps, source, origin, x)?,
        control @ Control::May { body, .. } => {
            super::alternatives::check_may(control)?;
            check_nodes_with_x(game, &body.steps, source, origin, x)?;
        }
        Control::If {
            condition,
            then_body,
            else_body,
        } => {
            super::history_turn::check_lesson_condition(game, condition)?;
            check_nodes_with_x(game, &then_body.steps, source, origin, x)?;
            if let Some(body) = else_body {
                check_nodes_with_x(game, &body.steps, source, origin, x)?;
            }
        }
        Control::Match {
            leader_body,
            follower_body,
            ..
        } => {
            check_nodes_with_x(game, &leader_body.steps, source, origin, x)?;
            check_nodes_with_x(game, &follower_body.steps, source, origin, x)?;
        }
        _ => return Err(unsupported("nested whole-card control")),
    }
    Ok(())
}

fn check_instruction(
    game: &Game,
    instruction: &Instruction,
    source: &SourceSpan,
    ability_source: &AbilitySource,
    x: Option<PaidX>,
) -> Result<()> {
    super::tokens::check_catalog(game, &instruction.action, source, x)?;
    super::tokens::equipment::check_catalog(game, &instruction.action)?;
    if matches!(instruction.action, Action::LimitBreak { .. }) {
        let (face, _) = printed_origin(&ability_source.origin)?;
        let ordinal = game.printed_face_ordinal(&source.card_no, face)?;
        if game.catalog.face(&source.card_no, ordinal)?["card_type"] != TREASURE {
            return Err(unsupported(
                "limit-break instruction requires a treasure source",
            ));
        }
    }
    super::transform::check_catalog(game, &instruction.action)?;
    nested::check(&instruction.action)?;
    nested::ability::check_action(&instruction.action)?;
    super::grant::check_action(&instruction.action)?;
    super::numeric::pilot::check_action(&instruction.action)?;
    if matches!(instruction.action, Action::RemoveAbility { .. }) {
        super::ability_suppression::check_loss(&instruction.action)?;
    }
    super::flip::check_action(&instruction.action)?;
    super::transfer::check_action(&instruction.action)?;
    check_grant_instruction(game, instruction, source, ability_source)?;
    if let Action::Delay { body, .. } = &instruction.action {
        check_nodes(game, &body.steps, source, ability_source)?;
    }
    if instruction.source != *ability_source {
        return Err(invalid("instruction has a foreign ability source"));
    }
    if !matches!(
        instruction.action,
        Action::Draw {
            mode: StepwiseMode::Exact,
            ..
        } | Action::RevealUntil { .. }
            | Action::Look {
                mode: StepwiseMode::Exact,
                ..
            }
            | Action::Damage {
                amount: DamageAmount::Uniform { .. } | DamageAmount::Allocation { .. },
                ..
            }
            | Action::Resource { .. }
            | Action::Counter { .. }
            | Action::Discard { .. }
            | Action::GameResult { .. }
            | Action::ScheduleTurn { .. }
            | Action::Dice { .. }
            | Action::Declare { .. }
            | Action::Reveal { .. }
            | Action::SummonRevealed { .. }
            | Action::RedirectAttack { .. }
            | Action::CopyOriginal { .. }
            | Action::Random { .. }
            | Action::PlayCard { .. }
            | Action::PlayAbility { .. }
            | Action::Move { .. }
            | Action::Destroy { .. }
            | Action::Life { .. }
            | Action::Banish { .. }
            | Action::Transform { .. }
            | Action::Posture { .. }
            | Action::Transfer { .. }
            | Action::FlipUp { .. }
            | Action::FlipDown { .. }
            | Action::Modify { .. }
            | Action::Delay { .. }
            | Action::Grant { .. }
            | Action::InstallEffect { .. }
            | Action::Search { .. }
            | Action::Token { .. }
            | Action::Equip { .. }
            | Action::LimitBreak { .. }
            | Action::BoxPilot { .. }
            | Action::RemoveAbility { .. }
            | Action::Order { .. }
            | Action::Shuffle { .. }
            | Action::RideDrive {
                operation: RideDriveOperation::GainDrive {},
                ..
            }
            | Action::MealRace {
                operation: MealRaceOperation::Race,
                ..
            }
    ) {
        return Err(unsupported("whole-card synchronous action"));
    }
    Ok(())
}

fn check_nodes(
    game: &Game,
    nodes: &[Located<Node>],
    source: &SourceSpan,
    ability_source: &AbilitySource,
) -> Result<()> {
    check_nodes_with_x(game, nodes, source, ability_source, None)
}

fn check_nodes_with_x(
    game: &Game,
    nodes: &[Located<Node>],
    source: &SourceSpan,
    ability_source: &AbilitySource,
    x: Option<PaidX>,
) -> Result<()> {
    for located in nodes {
        check_node_source(game, &located.source, source)?;
        match &located.node {
            Node::Instruction { instruction } => {
                super::tokens::check_action(&instruction.action, &located.source, x)?;
                check_instruction(game, instruction, source, ability_source, x)?;
            }
            Node::Control {
                control: control @ Control::Pay { on_paid, .. },
            } => {
                optional::check_costs(control, ability_source)?;
                check_nodes_with_x(game, &on_paid.steps, source, ability_source, x)?;
            }
            Node::Control {
                control: control @ Control::EachObject { body, .. },
            } if super::counters::iteration(control).is_some() => {
                super::counters::check_iteration(control)?;
                check_nodes_with_x(game, &body.steps, source, ability_source, x)?;
            }
            Node::Control { control } if projection(control).is_some() => {
                let projection =
                    projection(control).ok_or_else(|| invalid("missing evolution projection"))?;
                if projection.instruction.source != *ability_source {
                    return Err(invalid("foreign effect evolution source"));
                }
                check_nodes_with_x(game, &projection.body.steps[..1], source, ability_source, x)?;
            }
            Node::Control { control } if advance_entry::projection(control).is_some() => {
                let projection = advance_entry::projection(control)
                    .ok_or_else(|| invalid("missing Advance projection"))?;
                if projection.instruction.source != *ability_source {
                    return Err(invalid("foreign Advance source"));
                }
                for step in &projection.body.steps {
                    check_node_source(game, &step.source, source)?;
                }
                check_resolution_choice(projection.decision)?;
            }
            Node::Control {
                control:
                    control @ (Control::EachPlayer { .. }
                    | Control::May { .. }
                    | Control::Sequence { .. }
                    | Control::Repeat { .. }
                    | Control::Simultaneous { .. }
                    | Control::If { .. }
                    | Control::Match { .. }),
            } => check_nested_nodes(game, control, source, ability_source, x)?,
            Node::Control {
                control: Control::Mode { modes, .. },
            } => {
                for mode in modes {
                    check_nodes(game, &mode.body.steps, source, ability_source)?;
                }
            }
            Node::Capture { .. } => {}
            Node::Decision { decision } => check_resolution_choice(decision)?,
            Node::Control { .. } => {
                return Err(unsupported("whole-card synchronous node"));
            }
        }
    }
    Ok(())
}

fn check_grant_instruction(
    game: &Game,
    instruction: &Instruction,
    source: &SourceSpan,
    ability_source: &AbilitySource,
) -> Result<()> {
    if let Action::Grant {
        abilities,
        provider,
        ..
    } = &instruction.action
    {
        if abilities.iter().any(|granted| {
            matches!(granted, GrantedAbility::Definition { ability }
                if ability.qualification == AbilityQualification::UnionBurst)
        }) {
            return Err(unsupported("installed granted definition cannot be UB"));
        }
        check_granted_definitions(game, abilities, source, ability_source)?;
        if &provider.face != printed_origin(&instruction.source.origin)?.0 {
            return Err(unsupported("grant provider face"));
        }
    }
    Ok(())
}

fn check_node_source(game: &Game, span: &SourceSpan, source: &SourceSpan) -> Result<()> {
    if span.owner != source.owner || span.field != source.field || span.fragment != source.fragment
    {
        return Err(invalid("instruction source evidence mapping mismatch"));
    }
    game.check_nested_card_source(span, source)?;
    Ok(())
}

fn check_static_granted_definitions(game: &Game, located: &Located<Ability>) -> Result<()> {
    for effect in &located.node.declarations {
        if let Effect::Continuous {
            patch: CharacteristicPatch::GrantAbility { abilities },
            ..
        } = effect
        {
            for granted in abilities {
                if let GrantedAbility::Definition { ability } = granted
                    && (ability.active_zones != [ZoneKind::Field]
                        || static_keywords::is_static(ability)
                        || (equipment_definition(ability)
                            && located.node.active_zones != [ZoneKind::Equipment]))
                {
                    return Err(unsupported("continuous granted zone or transitive aura"));
                }
            }
            check_granted_definitions(game, abilities, &located.source, &located.node.source)?;
        }
    }
    Ok(())
}

fn equipment_definition(ability: &Ability) -> bool {
    ability.kind == AbilityKind::Activated || filter(ability).is_some()
}

fn check_granted_static(located: &Located<Ability>) -> Result<()> {
    if prevention::is_static(&located.node) {
        prevention::check(located, &located.node.declarations)
    } else if static_keywords::is_static(&located.node) {
        if located.node.declarations.iter().any(|effect| matches!(effect,
            Effect::Continuous { patch: CharacteristicPatch::GrantAbility { abilities }, .. }
                if abilities.iter().any(|ability| matches!(ability, GrantedAbility::Definition { .. })))) {
            return Err(unsupported("nested continuous definitions"));
        }
        static_keywords::check(located, &located.node.declarations)
    } else if located.node.active_zones == [ZoneKind::Field]
        && located.node.declarations.iter().all(|effect| {
            matches!(
                effect,
                Effect::CostModifier {
                    kind: CostKind::Play | CostKind::QuickActivation,
                    ..
                }
            )
        })
    {
        other_costs::check(located, &located.node.declarations)
    } else if super::grant::static_cost(&located.node) {
        Ok(())
    } else if is_required_static(&located.node) {
        attack_restrictions::check(located)
    } else {
        Err(unsupported("granted static definition"))
    }
}

fn check_granted_definitions(
    game: &Game,
    abilities: &[GrantedAbility],
    source: &SourceSpan,
    provider: &AbilitySource,
) -> Result<()> {
    for granted in abilities {
        let GrantedAbility::Definition { ability } = granted else {
            continue;
        };
        if printed_origin(&ability.source.origin)? != printed_origin(&provider.origin)? {
            return Err(invalid("granted definition has a foreign text provider"));
        }
        if !super::grant::supported_definition(ability) {
            return Err(unsupported("granted definition event"));
        }
        if ability.kind == AbilityKind::Static {
            check_granted_static(&Located {
                node: *ability.clone(),
                source: source.clone(),
            })?;
            continue;
        }
        check_header(ability)?;
        if ability.kind == AbilityKind::Activated {
            check_costs(ability, source)?;
        }
        let body = ability
            .body
            .as_ref()
            .ok_or_else(|| invalid("granted ability body"))?;
        let requirements = Requirements::derive_program(&Located {
            node: body.clone(),
            source: source.clone(),
        });
        if requirements
            .required
            .iter()
            .any(|requirement| requirement.capability.code == "action.grant")
        {
            return Err(unsupported("nested grant installation"));
        }
        check_nodes(game, &body.steps, source, &ability.source)?;
        admission::check_card(body, source, &ability.source, ability.trigger.as_ref())?;
        play::check(ability, source)?;
    }
    Ok(())
}

fn check_resolution_choice(decision: &Decision) -> Result<()> {
    match &decision.domain {
        ChoiceDomain::Abilities { .. } => nested::ability::check_choice(decision),
        ChoiceDomain::Objects { .. } | ChoiceDomain::Recipients { .. } => {
            selection::check_resolution(decision)
        }
        _ => Err(unsupported("whole-card synchronous node")),
    }
}
