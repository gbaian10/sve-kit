//! Authority-only D1 entry. No author input, public capability or wire program is admitted.

#![expect(
    clippy::wildcard_enum_match_arm,
    reason = "Closed requirement admission rejects all other runtime shapes before mutation."
)]

use self::card::play::PlayState;
use super::knowledge::PublishedKnowledge;
use super::object_table::{Locate, ObjectIdentities};
use super::{Frame, Game, Object, View};
use crate::game::object_state::{Flag, ObjectNumber};
use crate::game::player::observation::CardFace;
use crate::game::player::{ExchangeRouteChoice, InputCache, StopInputs};
use crate::game::player::{IntegerSource, Viewer};
use crate::game::rule_event::{EventCause, RuleEvent};
use crate::ir::BatchOutcome;
use crate::ir::LimitBreakEvent;
use crate::ir::ScheduleToken;
use crate::ir::effect_evolution::Specification;
use crate::ir::player_rules::PlayerRule;
use crate::ir::{
    AbilityChoiceKind, AbilityQualification, Action, ActionPattern, Arithmetic, Binding, Bool,
    BoxPilotMode, Capture, CaptureRef, CardName, CardQuantityOutcome, Cardinality, Characteristics,
    ChoiceDomain, Comparison, Control, CostOverride, CounterChangeEvent, DamageEvent,
    DamageQuantityOutcome, DamageRecipient, Decision, DecisionId, DecisionKind, Declinable,
    DestroyOutcome, DrawEvent, DriveCheckedEvent, DriveTriggerEvent, Effect, EffectId, ExecutionId,
    Expr, FlipOutcome, FusedEvent, Generation, InstallationSubjects, Instruction,
    InstructionContext, Int, IntFrozen, IntOperation, IntRead, LifeChangeEvent, Located,
    LookOutcome, MeasuredReceipt, ModeChoiceKind, ModeId, MoveMethod, MoveOutcome, Nat, NatFrozen,
    NatOperation, NatRead, Node, ObjectFrozen, ObjectOperand, ObjectRef, OrderOutcome, PlayerId,
    PlayerRef, PlayerRelation, PlayerResource, PlayerSet, PostureEvent, Predicate, Program,
    Quantity, ReceiptId, ReceiptLocation, RecipientSet, Requirements, ResolvedRecipients,
    RuntimeAbilitySource, RuntimeDamageRecipient, ScopeId, SearchOutcome, SearchReplacementAnswer,
    Selector, SourceSpan, StepwiseAnswer, StepwiseMode, TokenOutcome, TransformOutcome,
    TriggerIcon, Visibility, WellFormedProgram, ZoneKind,
};
use crate::ir::{
    AssociationId, BanishOutcome, DiscardEvent, DiscardOutcome, DriveGainedEvent, EvolveEvent,
    FaceId, PaymentEvent, PaymentResult, QuickWindow, RaceEvent,
};
use crate::ir::{DiceEvent, EquipEvent};
use crate::ir::{phase_restrictions as phase_rules, shuffle as shuffle_shape};
use crate::{EngineFailure, Result, invalid};
use alloc::collections::{BTreeMap, VecDeque};
use alloc::sync::Arc;
use core::result;
use core::slice::from_ref;
use serde::ser::Error as _;
use serde::{Serialize as _, Serializer};
use serde_json::{Value, json};
use sve_battle_contract::presentation::NoticeKind;

use crate::ir::RevealUntilOutcome;

mod ability_suppression;
mod admission;
pub(in crate::game) mod memo;
pub(crate) use admission::{AdmittedCard, CandidateAdmission};
mod aggregates;
mod conditions;
pub(in crate::game) use ability_suppression::SuppressionState;
mod allocation;
mod damage;
pub(in crate::game) use damage::DamageOccurrence;
pub use damage::ReplacementOption;
mod alternatives;
mod battle_damage_basis;
mod by_kind;
mod card;
pub(super) use card::prevention::Label;
mod copied_print;
pub(in crate::game::internal) mod copy_on_write;
use copy_on_write::CopyOnWrite;
mod cost;
mod counters;
mod declaration;
mod dice;
mod discard;
mod draw_restrictions;
mod drive;
mod duration;
mod earth;
mod event_reads;
mod repeated_moves;
mod spell_chain;
pub(in crate::game) use card::ability_restrictions::AbilityLock;
pub(in crate::game) use card::attack_restrictions::AttackLock;
mod receipt_counts;
mod receipt_members;
pub(in crate::game) use drive::LeaderAttackLock;
mod flip;
mod grant;
mod history_turn;
mod limit_break;
mod transfer;
pub(super) use history_turn::{AbilityPlayHistoryFact, StatGainHistoryFact, SubjectHistoryFact};
pub(in crate::game) use history_turn::{DamageHistoryFact, DiceHistoryFact};
mod fact_log;
mod field_entry;
pub(in crate::game) use field_entry::FieldEntry;
mod life;
mod movement;
pub(in crate::game) use movement::zone_capacity;
mod kind_change;
mod number_plan;
mod numeric;
mod observation;
mod ordering;
mod phase_restrictions;
mod play_target_cost;
mod player;
mod player_rules;
mod player_stages;
mod posture;
mod processing;
use processing::Queued;
pub use processing::{
    CostPaymentPurpose, CostSpecPayment, CostStepPayment, ExchangeMaterialPayment, ExchangePayment,
    NumberDeclaration, PlayDeclaration, PlayPhase, PpPayment, QuestionStage, TargetDeclaration,
};
pub(in crate::game) use processing::{observed_processing, public_number_declaration};
mod random_sample;
mod resource;
mod reveal;
mod reveal_until;
mod scheduled_turn;
mod search;
mod shuffle;
mod stat_presence;
mod terminal;
mod tokens;
mod transform;
mod victory;
pub use terminal::Terminal;

mod source;
pub(in crate::game) use source::{EntrySource, SourceSnapshot};
mod values;

pub use allocation::{DamageShare, DistributionDomain, DistributionMember};
pub(super) use card::prevention::PreventionState;
pub use card::quick::QuickOption;
pub use card::{
    Activation, CardEntry, CardPlay, PendingOption, QuotaDomain, QuotaSelection, ResumeStage,
    TargetDomain, TargetRoleAssignment, TargetRoleDomain,
};
pub(super) use card::{
    CardRuntime, EvolutionDeclaration, ExecutionControl, GrantedInstanceKey, PrintedInstanceKey,
};
pub(super) use cost::CostState;
pub(super) use grant::KeywordState;
pub use movement::MovementFact;
pub(super) use numeric::NumericState;
pub use numeric::StatChangeFact;
pub use ordering::OrderCard;
pub(super) use posture::StandLock;
pub use resource::ResourceOutcome;
pub use search::{SearchAnswer, SearchDomain, SearchGroup, SearchPartitionDomain};

/// Internal context pinned to the game's immutable catalogue and one source generation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Context {
    /// Physical source in the match authority, never an author identifier.
    pub source: String,
    /// The generation that owns this execution.
    pub generation: Generation,
    /// Controller fixed for this execution, seat 1 or 2.
    pub controller: PlayerId,
}

/// Opaque handle to a successful synthetic proper play, issued only by the authority.
#[derive(Clone, Debug)]
pub struct ProperPlay {
    execution: u64,
    association: Arc<()>,
}

#[derive(Clone, Debug)]
pub(super) struct PreparedPlay {
    association: Arc<()>,
    context: Context,
    program: admission::AdmittedProgram,
    timestamp: u64,
}

/// Unforgeable-through-wire input coordinate. Every new question advances its epoch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecisionToken {
    /// Execution identity allocated by the authority.
    pub execution: ExecutionId,
    /// Instruction-local decision point.
    pub decision: DecisionId,
    /// One occurrence, including each before-draw question.
    pub epoch: u64,
}

/// Authorized input without receipts, bindings or the pending program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecisionView {
    /// Required response coordinate.
    pub token: DecisionToken,
    /// Authorized actor.
    pub actor: PlayerId,
    /// Input shape with identities authorized for this actor, never hidden object IDs.
    pub domain: InputDomain,
}

/// Public printed coordinates identify a definition without exposing its runtime identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AbilityOption {
    /// Handle scoped to the current question.
    pub handle: u64,
    /// Printed source card, including the provider of a granted definition.
    pub source_card: String,
    /// One-based printed source line.
    pub source_line: u32,
    /// Printed source section when the definition comes from a related card.
    pub source_section: Option<String>,
}

/// First-slice input shapes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputDomain {
    /// A public die result and the remaining optional rerolls; answer zero or one.
    DiceReroll {
        /// Currently visible face before the next optional reroll.
        value: Nat,
        /// Unused permissions for this roll.
        remaining: Nat,
    },
    /// Current effective definitions addressed only by this question's handles.
    Abilities(Vec<AbilityOption>),
    /// Select evolution-equivalent resources and optionally substitute one EP for one PP.
    ResourceEntryPayment {
        /// Private, question-scoped resource choices.
        materials: TargetDomain,
        /// Whether one EP may replace one PP in this payment.
        ep_allowed: bool,
    },
    /// CR 12.8.2: enter standing, then optionally act before continuing the rule procedure.
    WardEntry {
        /// Printed identity known to the entering controller, without a hidden object ID.
        card: String,
        /// Public printed name of this arriving face.
        name: String,
        /// The controller's current source zone, before the batch moves.
        zone: String,
        /// One-based position when the actor can locate the arriving card.
        position: Option<u64>,
    },
    /// Legal private plays plus an explicit Pass, bound to the current rule procedure.
    Quick {
        /// Authority-selected rule window.
        window: QuickWindow,
        /// Token-local action handles; Pass is always available separately.
        options: Vec<QuickOption>,
    },
    /// Accept or decline this card play's single material exchange.
    OptionalCost,
    /// Public materials selected before any payment.
    CostMaterials(TargetDomain),
    /// Continue or stop before exactly one draw attempt.
    BeforeDraw,
    /// Public occurrence handles for exactly one player at the current check timing.
    Pending(Vec<PendingOption>),
    /// Select one simultaneous fact before its limited per-turn admission commits.
    TriggerQuota(QuotaDomain),
    /// One natural number in the checked inclusive range.
    Integer(Cardinality),
    /// Rules names from the immutable public catalogue.
    DeclareName(Vec<String>),
    /// Token-scoped handles and printed information, visible only to the chooser.
    Order(Vec<OrderCard>),
    /// Order the public replacement occurrences affecting one damage recipient.
    DamageReplacements(Vec<ReplacementOption>),
    /// Optional public trigger icon and token-local follower designations.
    DriveTrigger {
        /// Verified icon on the revealed card.
        icon: TriggerIcon,
        /// Only controller field followers, without physical identities.
        targets: Vec<OrderCard>,
    },
    /// One complete search selection, including all printed groups.
    Search(SearchDomain),
    /// One printed destination allocation from the frozen remaining found set.
    SearchPartition(SearchPartitionDomain),
    /// Frozen recipients addressed only by this question's handles.
    Distribution(DistributionDomain),
    /// Keep the original hand movement or apply the checked optional replacement.
    SearchReplacement,
    /// Public field candidates and strict play-time cardinality.
    Targets(TargetDomain),
    /// Public name combinations offered before any token object exists; handles are indices.
    TokenCapacity {
        /// Complete legal combinations, preserving printed token order.
        choices: Vec<Vec<String>>,
    },
    /// Printed mode identifiers and the evaluated count limit.
    Modes {
        /// Printed identifiers in resolution order.
        modes: Vec<ModeId>,
        /// Printed lower bound and optional fixed upper bound.
        cardinality: Cardinality,
        /// Evaluated maximum; answers are additionally capped by the available modes.
        count: Nat,
    },
}

/// Internal answer, checked against actor and the entire decision token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// One handle from the current effective ability question.
    Ability(u64),
    /// Answer the current resource entry payment without exposing physical resource identities.
    ResourceEntryPayment {
        /// Resource handles valid only for the current question.
        materials: Vec<u64>,
        /// Replace exactly one PP with one EP.
        use_ep: bool,
    },
    /// Accept or decline only the current Ward entry posture choice.
    WardEntry(bool),
    /// One Quick action handle, or an explicit Pass (`None`).
    Quick(Option<u64>),
    /// The dedicated exchange decision; independent of its payment result.
    OptionalCost(bool),
    /// Exact token-scoped material handles.
    CostMaterials(Vec<u64>),
    /// Answer the current before-draw occurrence.
    Stepwise(StepwiseAnswer),
    /// Exactly one occurrence handle from the current pending-order question.
    Pending(u64),
    /// One candidate from the current simultaneous quota question.
    TriggerQuota(u64),
    /// Answer a bounded integer decision.
    Integer(Nat),
    /// An exact rules name from the active declaration question.
    DeclareName(String),
    /// Complete permutation of this question's handles, in top-to-bottom order.
    Order(Vec<u64>),
    /// Accept the revealed icon and optionally designate one eligible follower.
    DriveTrigger {
        /// Whether to execute the complete icon procedure.
        accept: bool,
        /// Token-local follower handle, only for Critical or Stand.
        target: Option<u64>,
    },
    /// Token-scoped handles; never physical object references.
    Search(SearchAnswer),
    /// Fresh handles for the current destination allocation only.
    SearchPartition(Vec<u64>),
    /// Exactly one nonnegative share per frozen recipient.
    Distribution(Vec<DamageShare>),
    /// Destination choice for the already frozen found set; never another selection.
    SearchReplacement(SearchReplacementAnswer),
    /// Token-scoped target handles.
    Targets(Vec<u64>),
    /// Target selection and its complete role partition, answered atomically.
    TargetsWithRoles {
        /// Selected handles from this question.
        targets: Vec<u64>,
        /// One assignment for every advertised role.
        roles: Vec<TargetRoleAssignment>,
    },
    /// One token-scoped public name combination handle.
    TokenCapacity(u64),
    /// Unique printed mode identifiers; resolution always follows printed order.
    Modes(Vec<ModeId>),
}

/// Typed instruction outcomes retained only by the authority.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstructionOutcome {
    /// Child receipts published together after one shared-capacity commit.
    Batch(BatchOutcome),
    /// One distinct occurrence inserted before the previously scheduled next turn.
    ScheduledTurn(ScheduleToken),
    /// The public number fixed by one declaring instruction.
    Declared(Nat),
    /// A completed shuffle, with no projectable object or position result.
    Shuffled,
    /// Same field generations whose controller actually changed.
    Transferred(Vec<ObjectRef>),
    /// Actual before/after counter values, including an unchanged result.
    Counter(CounterChangeEvent),
    /// One atomic transfer preserves both holders' before and after values.
    CounterMove {
        /// Counters removed from the source generation.
        from: CounterChangeEvent,
        /// Counters added to the recipient generation.
        to: CounterChangeEvent,
    },
    /// The formal child execution, absent when the selected play was impossible.
    NestedPlay(Option<ExecutionId>),
    /// Whether the controller accepted an optional body.
    Optional(bool),
    /// A completed effect-evolution attempt without a successful evolution.
    EvolutionFailed,
    /// One effect-driven ordinary evolution and its live physical association.
    Evolution {
        /// The public before/after evolution fact.
        event: Box<EvolveEvent>,
        /// The same live base/form association used by printed ability sources.
        association: AssociationId,
    },
    /// Tokens successfully created and placed, after applying destination capacity.
    Token(TokenOutcome),
    /// One completed limit break, if the source and follower could perform it.
    LimitBreak(Option<LimitBreakEvent>),
    /// Successful equipment associations, after physical token creation.
    Equipped(Vec<EquipEvent>),
    /// Source generations successfully changed from printed amulets into followers.
    Piloted(Vec<ObjectRef>),
    /// Field generations which actually entered the boxed state.
    Boxed(Vec<ObjectRef>),
    /// Actual body resource recovery, independent of cost payment.
    Resource(ResourceOutcome),
    /// Successful discards and their physical movements, independent of destruction.
    Discard(DiscardOutcome),
    /// Requested life operation's actual before/after values, including no change.
    Life(LifeChangeEvent),
    /// Evolve-deck cards successfully turned face down.
    Flip(FlipOutcome),
    /// Successful body posture changes, empty when every subject already has that posture.
    Posture(Vec<PostureEvent>),
    /// The whole exchange, available only after the complete card payment.
    ExchangePayment(PaymentResult),
    /// One complete banishment with its original and resulting generations.
    Banish(BanishOutcome),
    /// Original banished generations and freshly allocated replacement tokens.
    Transform(TransformOutcome),
    /// One completely paid cost step; incomplete payment aborts the entire activation.
    Payment {
        /// Equal requested and actual quantity for a successful step.
        quantity: Quantity,
        /// Object generations used to pay the step, empty for resource payments.
        subjects: Vec<ObjectRef>,
        /// Frozen information for Fusion materials or a follower moved to the cemetery.
        characters: Vec<Characteristics>,
    },
    /// One outcome for the whole draw instruction.
    Cards(CardQuantityOutcome),
    /// Sum of positive damage actually applied to still-valid recipients.
    Damage(DamageQuantityOutcome),
    /// Ordinary movement results, without destruction semantics.
    Move(MoveOutcome),
    /// Destruction successes and every attempted movement.
    Destroy(DestroyOutcome),
    /// Fixed generations receiving an installed effect.
    Installed(Vec<ObjectRef>),
    /// Fixed generations receiving basic printed keywords.
    Granted(Vec<ObjectRef>),
    /// Publicly revealed generations; no subsequent private selector authority.
    Revealed(Vec<ObjectRef>),
    /// Private generations sampled without movement or publication.
    Sampled(Vec<ObjectRef>),
    /// Objects observed without movement or a generation change.
    Look(LookOutcome),
    /// The publicly revealed prefix, its matching subset and whether the cursor reached the end.
    RevealUntil(RevealUntilOutcome),
    /// Successful same-deck ordering; never a cross-zone movement.
    Order(OrderOutcome),
    /// Complete checks in printed order, after each icon and final movement.
    DriveChecks(Vec<DriveCheckedEvent>),
    /// Frozen generations receiving one characteristic effect instance.
    Modified {
        /// Allocated only when at least one current subject receives the effect.
        effect: Option<EffectId>,
        /// Successful subjects, deduplicated at instruction start.
        subjects: Vec<ObjectRef>,
    },
    /// Found and proved old generations, distinct from successful movement.
    Search(SearchOutcome),
}

/// Authority result. This type intentionally has no player/wire serialization.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Progress {
    /// Whether resolution reached its rules checkpoint.
    pub complete: bool,
    /// Completed instruction results indexed by their typed producer's slot.
    pub receipts: BTreeMap<ReceiptId, InstructionOutcome>,
    /// Typed facts; private draw objects must be projected before delivery.
    pub facts: Vec<Fact>,
}

/// Physical facts used by the shared rule transitions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fact {
    /// One Fusion execution with its frozen material traits and explicit source follow.
    Fused(FusedEvent),
    /// One race fact, independent of the number of meal resources paid.
    Raced(RaceEvent),
    /// First acquisition of Drive by this field generation.
    DriveGained(DriveGainedEvent),
    /// Only a completed keyword payment produces this public cost component.
    Payment {
        /// The payer remains known after the paid amulet leaves.
        player: PlayerId,
        /// This component excludes ordinary counter removals.
        event: PaymentEvent,
    },
    /// Accepted trigger effect, before the revealed card leaves the trigger zone.
    DriveTrigger(Box<DriveTriggerEvent>),
    /// One completed Drive check and its actual destination.
    DriveChecked(Box<DriveCheckedEvent>),
    /// Effect-driven evolution; it does not count as playing an evolution ability.
    Evolved(Box<EvolveEvent>),
    /// One successfully created equipment attached to a field generation.
    Equipped(EquipEvent),
    /// A card actually discarded from the actor's hand.
    Discard(Box<DiscardEvent>),
    /// A direct nonzero leader life change, independent of damage.
    LifeChange(LifeChangeEvent),
    /// A card has completed intrinsic costs and, for field cards, the capacity check.
    CardPlayed {
        /// Authority producer for this card play.
        execution: ExecutionId,
        /// Card generation in Resolution.
        object: ObjectRef,
        /// Player who played this card.
        controller: PlayerId,
    },
    /// Body, card movement and end-of-resolution cleanup are complete.
    CardResolved {
        /// The same producer as `CardPlayed`.
        execution: ExecutionId,
        /// The original Resolution generation, never the later cemetery or field generation.
        object: ObjectRef,
        /// The same player as `CardPlayed`.
        controller: PlayerId,
    },
    /// A fully paid activation, before its body.
    AbilityPlayed {
        /// Authority execution producer.
        execution: ExecutionId,
        /// Fixed holder generation, instance and controller.
        source: RuntimeAbilitySource,
        /// Qualification of this proper play, recorded once before its body.
        qualification: AbilityQualification,
    },
    /// Body and end-of-resolution cleanup completed, before check timing.
    AbilityResolved {
        /// Authority execution producer.
        execution: ExecutionId,
        /// The same producer as the play fact.
        source: RuntimeAbilitySource,
    },
    /// A successful posture cost, body instruction or rule-owned Ward entry change.
    Posture(PostureEvent),
    /// A performed full-source shuffle, even when the deck has zero or one member.
    Shuffled {
        /// Owner of the complete source deck.
        player: PlayerId,
    },
    /// A successful individual draw.
    Draw(DrawEvent),
    /// A completed search decision. Cards remain in the applicable private or reveal record.
    DeckSearched {
        /// The player who searched their deck.
        player: PlayerId,
    },
    /// A positive damage application.
    Damage(DamageEvent),
    /// One roll with its accepted value; reroll attempts are not separate facts.
    Dice(DiceEvent),
    /// A number an effect had this player declare, public from the moment it is fixed.
    /// The declaring instruction records it once, before any later text reads the number.
    Declared {
        /// The player who declared.
        player: PlayerId,
        /// The declared number.
        value: Nat,
    },
    /// A public card name fixed before later instructions inspect any hidden card.
    NameDeclared {
        /// Player who declared the name.
        player: PlayerId,
        /// Rules name from the pinned snapshot.
        name: CardName,
    },
    /// One physical movement, including its action method and causal execution.
    Movement(Box<MovementFact>),
    /// One explicit numeric instruction's nonzero facets for one subject.
    StatChange(StatChangeFact),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Slot {
    Ability {
        source: Option<RuntimeAbilitySource>,
        filter: AbilityChoiceKind,
    },
    Created(Vec<ObjectRef>),
    Recipients {
        members: Vec<RuntimeDamageRecipient>,
        characteristics: Vec<(ObjectRef, card::selection::TargetCharacteristics)>,
    },
    Integer(Int),
    Natural(Nat),
    Name(CardName),
    Names(Vec<CardName>),
    Boolean(Bool),
    Player(PlayerId),
    Objects {
        members: Vec<ObjectRef>,
        on_field_at_capture: bool,
    },
}

#[derive(Clone, Debug)]
enum Wait {
    DeclareName(Binding<CardName>),
    Dice(Box<dice::RollWait>),
    Ability(card::AbilityWait),
    ResourceEntryPayment(card::resource_entry::ResourceEntryWait),
    Discard(discard::HandWait),
    CostDiscard(discard::HandWait),
    WardEntry {
        face: CardFace,
        reference: ObjectRef,
        links: player::CandidateLinks,
        search: Option<Box<search::SearchArrival>>,
    },
    OptionalCost,
    ResolutionPayment(card::optional::ResolutionPayment),
    CostMaterials(card::exchange::MaterialWait),
    ExchangeRoute {
        affordable: Vec<usize>,
        quotes: Vec<ExchangeRouteChoice>,
    },
    MaterialParameter(card::material::MaterialWait),
    TriggerQuota {
        count: usize,
    },
    Targets(Arc<card::selection::TargetWait>),
    RecipientTargets(card::recipient_targets::RecipientWait),
    ResolutionTargets(Arc<card::selection::TargetWait>),
    Modes(card::play::ModeWait),
    Alternative(alternatives::AlternativeWait),
    May {
        body: Program,
        binding: Binding<Nat>,
        receipt: ReceiptId,
    },
    TokenCapacity(Box<tokens::CapacityWait>),
    TokenAllocation(Box<tokens::AllocationWait>),
    TransformTemplates(Box<transform::TemplateWait>),
    MovementCapacity(Box<movement::CapacityWait>),
    Distribution(allocation::DistributionWait),
    Order(ordering::OrderWait),
    DamageReplacements(Box<damage::DamageRun>),
    Drive(Box<drive::DriveWait>),
    Search(search::SearchWait),
    SearchPartition(search::PartitionWait),
    SearchReplacement(search::ReplacementWait),
    Integer {
        binding: declaration::NumberBinding,
        bounds: Cardinality,
        source: IntegerSource,
        purpose: super::player::QuestionPurpose,
        declaration: Option<ReceiptId>,
    },
    Draw {
        instruction: Box<Instruction>,
        player: PlayerId,
        requested: Int,
        actual: Nat,
        remaining: u64,
    },
}

#[derive(Clone, Copy, Debug)]
pub(super) enum DeclarationMode {
    Live,
    Probe,
}

/// Which id "this execution" names in history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::game::internal) enum Naming {
    Own,
    // A provider reads a declaration without being an execution; it names whatever execution
    // the IR epoch holds when asked, as it always has.
    Epoch,
}

#[derive(Clone, Debug)]
pub(super) struct Execution {
    plan: Option<Arc<admission::BodyPlan>>,
    terminated: bool,
    context: Context,
    id: ExecutionId,
    naming: Naming,
    timestamp: u64,
    ids: ObjectIdentities,
    todo: VecDeque<Queued>,
    slots: BTreeMap<(ScopeId, u64), Slot>,
    receipts: BTreeMap<ReceiptId, InstructionOutcome>,
    cost_materials: BTreeMap<ReceiptId, Vec<ObjectRef>>,
    hand_cost_groups: BTreeMap<ReceiptId, card::selection::groups::GroupConstraints>,
    fusion_material_pending: Vec<card::triggers::PendingOccurrence>,
    movement_capacity: BTreeMap<(ReceiptId, u32), Vec<movement::ArrivalMember>>,
    material_selections: BTreeMap<(ScopeId, u64), card::material::MaterialWait>,
    effect_evolution_destinations: BTreeMap<(ScopeId, u64), (Specification, ObjectRef)>,
    facts: fact_log::Facts,
    waiting: Option<(DecisionView, Wait)>,
    question_stage: Option<QuestionStage>,
    play_phase: Option<PlayPhase>,
    processing_disclosure: CopyOnWrite<processing::ProcessingDisclosure>,
    number_declarations: Vec<NumberDeclaration>,
    play_declarations: Vec<PlayDeclaration>,
    pp_payments: Vec<PpPayment>,
    cost_spec_payments: Vec<CostSpecPayment>,
    exchange_payments: Vec<ExchangePayment>,
    target_declarations: Vec<TargetDeclaration>,
    destroy_guards: Vec<ObjectRef>,
    look_viewers: BTreeMap<ReceiptId, PlayerId>,
    player_receipt_links: BTreeMap<ReceiptId, player::CandidateLinks>,
    reveals: Vec<reveal::PublicReveal>,
    allocations: BTreeMap<(ScopeId, u64), allocation::Allocation>,
    origin: Option<Arc<Game>>,
    ability: Option<RuntimeAbilitySource>,
    source_information: Option<CopyOnWrite<source::SourceInformation>>,
    trigger_occurrence: Option<u64>,
    event_reads: event_reads::EventReads,
    // Answers retain the same captured target facts across forks until a rule updates them.
    targets: BTreeMap<(ScopeId, u64), Arc<card::selection::TargetWait>>,
    selected_target_names: BTreeMap<(ScopeId, u64), play_target_cost::SelectedNames>,
    play: Option<CopyOnWrite<PlayState>>,
    spell: bool,
    field_entry: bool,
    declaration_mode: DeclarationMode,
    play_origin: Option<ZoneKind>,
    play_origin_object: Option<ObjectRef>,
    card_payment: Option<(FaceId, ReceiptId)>,
    play_counts: BTreeMap<u32, (Nat, Nat)>,
    ward_entries: Vec<(ObjectRef, bool)>,
    copied_holder: Option<ObjectRef>,
    creating: Option<tokens::Creation>,
    nested: Option<Box<card::nested::Continuation>>,
    cost_override: Option<CostOverride>,
    play_origin_player: Option<PlayerId>,
    procedures: Vec<player_stages::ProcedureLocals>,
    /// Player-event journal position when this execution was created.
    began: u64,
    repeats: repeated_moves::State,
}

#[expect(
    clippy::ref_option,
    reason = "Serde serialize_with requires a reference to the field."
)]
pub(super) fn serialize_idle<S>(
    value: &Option<Arc<Execution>>,
    serializer: S,
) -> result::Result<S::Ok, S::Error>
where
    S: Serializer,
{
    if value.is_some() {
        return Err(S::Error::custom(
            "active internal IR executions have no save format",
        ));
    }
    Option::<()>::None.serialize(serializer)
}

pub(super) fn serialize_prepared<S>(
    value: &BTreeMap<u64, PreparedPlay>,
    serializer: S,
) -> result::Result<S::Ok, S::Error>
where
    S: Serializer,
{
    if !value.is_empty() {
        return Err(S::Error::custom(
            "unresolved proper plays have no save format",
        ));
    }
    serializer.serialize_none()
}

impl Game {
    /// Execute a fully checked closed body after checking every runtime requirement.
    ///
    /// # Errors
    /// Rejects unsupported whole trees, incompatible contexts and evaluation failures atomically.
    pub fn execute_internal(
        &mut self,
        program: &WellFormedProgram,
        source: &SourceSpan,
        context: Context,
    ) -> Result<Progress> {
        let before = self.clone();
        let result = self
            .prepare_internal_play(program, source, context)
            .and_then(|play| self.execute_internal_play(&play));
        if result.is_err() {
            *self = before;
            return result;
        }
        if let Some(execution) = self.typed.as_mut().map(Arc::make_mut) {
            // This entry owns preparation too, so deferred failures must undo both phases.
            execution.origin = Some(before.into_origin(StopInputs::default()));
        }
        result
    }

    /// Commit the proper-play fact for an admitted synthetic closed body.
    /// This authority-only harness does not perform a card's targets or payment procedure.
    ///
    /// # Errors
    /// Rejects unsupported trees and contexts without issuing an execution or timestamp.
    pub fn prepare_internal_play(
        &mut self,
        program: &WellFormedProgram,
        source: &SourceSpan,
        context: Context,
    ) -> Result<ProperPlay> {
        if self.card_runtime.requires_typed_play() {
            return Err(unsupported("synthetic play cannot bypass loaded triggers"));
        }
        let program = admission::compile(program, source)?;
        self.prepare_admitted_internal_play(program, context)
    }

    fn prepare_admitted_internal_play(
        &mut self,
        program: admission::AdmittedProgram,
        context: Context,
    ) -> Result<ProperPlay> {
        self.internal_context(&context)?;
        let execution = self
            .state
            .ir_epoch
            .value()
            .checked_add(1)
            .ok_or_else(|| invalid("IR epoch exhausted"))?;
        let timestamp = self
            .state
            .ir_play_clock
            .value()
            .checked_add(1)
            .ok_or_else(|| invalid("proper play time exhausted"))?;
        self.set_ir_epoch(execution);
        self.set_play_clock(timestamp);
        let association = Arc::new(());
        self.prepared.insert(
            execution,
            PreparedPlay {
                association: Arc::clone(&association),
                context,
                program,
                timestamp,
            },
        );
        Ok(ProperPlay {
            execution,
            association,
        })
    }

    /// Resolve the exact body/context bound to a previously committed proper play.
    ///
    /// # Errors
    /// Rejects missing or consumed play handles and restores all authority on failure.
    pub fn execute_internal_play(&mut self, play: &ProperPlay) -> Result<Progress> {
        let prepared = self
            .prepared
            .get(&play.execution)
            .cloned()
            .ok_or_else(|| invalid("missing proper play association"))?;
        if !Arc::ptr_eq(&play.association, &prepared.association) {
            return Err(invalid("foreign proper play association"));
        }
        // Admission is pure over the immutable checked body; only the context can go stale.
        self.internal_context(&prepared.context)?;
        let before = Arc::new(self.clone());
        let published = before.published_knowledge();
        let result = (|| {
            self.prepared.remove(&play.execution);
            let mut execution = Execution {
                plan: Some(prepared.program.plan()),
                terminated: false,
                context: prepared.context,
                id: ExecutionId(play.execution),
                naming: Naming::Own,
                timestamp: prepared.timestamp,
                ids: self.internal_identities()?,
                todo: prepared
                    .program
                    .program()
                    .steps
                    .iter()
                    .map(|step| step.node.clone().into())
                    .collect(),
                slots: BTreeMap::new(),
                procedures: Vec::new(),
                repeats: repeated_moves::State::default(),
                receipts: BTreeMap::new(),
                cost_materials: BTreeMap::new(),
                hand_cost_groups: BTreeMap::new(),
                fusion_material_pending: vec![],
                movement_capacity: BTreeMap::new(),
                material_selections: BTreeMap::new(),
                effect_evolution_destinations: BTreeMap::new(),
                facts: fact_log::Facts::default(),
                waiting: None,
                question_stage: None,
                play_phase: None,
                processing_disclosure: CopyOnWrite::default(),
                number_declarations: Vec::new(),
                play_declarations: Vec::new(),
                pp_payments: Vec::new(),
                cost_spec_payments: Vec::new(),
                exchange_payments: Vec::new(),
                target_declarations: Vec::new(),
                destroy_guards: Vec::new(),
                look_viewers: BTreeMap::new(),
                player_receipt_links: BTreeMap::new(),
                reveals: Vec::new(),
                allocations: BTreeMap::new(),
                origin: Some(Arc::clone(&before)),
                ability: None,
                source_information: None,
                trigger_occurrence: None,
                event_reads: event_reads::EventReads::default(),
                targets: BTreeMap::new(),
                selected_target_names: BTreeMap::new(),
                play: None,
                spell: false,
                field_entry: false,
                declaration_mode: DeclarationMode::Live,
                play_origin: None,
                play_origin_object: None,
                card_payment: None,
                play_counts: BTreeMap::new(),
                ward_entries: Vec::new(),
                copied_holder: None,
                creating: None,
                nested: None,
                cost_override: None,
                play_origin_player: None,
                began: self.player_event_serial(),
            };
            self.internal_run(&mut execution, &published)?;
            let progress = execution.progress();
            if !progress.complete && !execution.terminated {
                processing::disclose_source(self, &mut execution);
                self.typed = Some(Arc::new(execution));
            }
            Ok(progress)
        })();
        if result.is_err() {
            *self = Arc::unwrap_or_clone(before);
        }
        result
    }

    /// Resume only the exact outstanding occurrence and its authorized actor.
    ///
    /// # Errors
    /// Invalid answers preserve the question; failed commits restore the execution origin.
    pub fn answer_internal(
        &mut self,
        actor: PlayerId,
        token: DecisionToken,
        answer: Answer,
    ) -> Result<Progress> {
        if self
            .typed
            .as_ref()
            .is_some_and(|execution| execution.ability.is_some() || execution.field_entry)
        {
            return Err(invalid("formal play requires answer_internal_card"));
        }
        self.answer_internal_step(actor, token, answer, &mut false)
    }

    #[expect(
        clippy::too_many_lines,
        reason = "All answer variants share one transaction and its two authoritative rollback scopes."
    )]
    fn answer_internal_step(
        &mut self,
        actor: PlayerId,
        token: DecisionToken,
        answer: Answer,
        validated: &mut bool,
    ) -> Result<Progress> {
        let probing = self
            .typed
            .as_deref()
            .is_some_and(Execution::probing_declaration);
        // With a play origin, a failed answer either returns there or has only changed `typed`;
        // Drive and nested ability answers change the game first, so they keep a full snapshot.
        let returns_to_origin = !probing
            && self.typed.as_deref().is_some_and(|execution| {
                execution.origin.is_some()
                    && !matches!(
                        execution.waiting,
                        Some((_, Wait::Drive(_) | Wait::Ability(_)))
                    )
            });
        let before = (!probing && !returns_to_origin).then(|| self.clone());
        let epoch = self.state.ir_epoch.value();
        let typed = if returns_to_origin {
            self.typed.clone()
        } else {
            None
        };
        let published = self.published_knowledge();
        let concealed = self
            .concealed_declaration()
            .map(|(_, controller)| controller);
        let mut rollback = None;
        let result = (|| {
            let mut continuation = self
                .typed
                .take()
                .ok_or_else(|| invalid("no internal input point"))?;
            let execution = Arc::make_mut(&mut continuation);
            let (view, wait) = execution
                .waiting
                .take()
                .ok_or_else(|| invalid("no pending question"))?;
            if view.actor != actor || view.token != token {
                return Err(invalid("wrong actor or stale internal answer"));
            }
            // Transaction rollback restores the phase if the answer type is rejected.
            execution.question_stage = None;
            match (wait, answer) {
                (Wait::DeclareName(binding), Answer::DeclareName(name)) => {
                    let InputDomain::DeclareName(options) = view.domain else {
                        return Err(invalid("invalid name declaration question"));
                    };
                    if options.binary_search(&name).is_err() {
                        return Err(invalid("card name is not in the declaration domain"));
                    }
                    rollback = execution.answer_origin(validated);
                    execution
                        .slots
                        .insert(binding.key(), Slot::Name(CardName(name.clone())));
                    execution.record_fact(
                        self,
                        Fact::NameDeclared {
                            player: actor,
                            name: CardName(name),
                        },
                    );
                }
                (Wait::Ability(wait), Answer::Ability(handle)) => {
                    let source = wait.validate(self, execution, handle)?;
                    rollback = execution.answer_origin(validated);
                    wait.bind(execution, Some(source));
                }
                (
                    Wait::ResourceEntryPayment(wait),
                    Answer::ResourceEntryPayment { materials, use_ep },
                ) => {
                    let payment = wait.validate(&materials, use_ep)?;
                    rollback = execution.answer_origin(validated);
                    execution
                        .play
                        .as_mut()
                        .and_then(|play| play.resource_entry.as_mut())
                        .ok_or_else(|| invalid("missing resource entry payment"))?
                        .selected = Some(payment);
                }
                (Wait::CostDiscard(wait), Answer::CostMaterials(handles)) => {
                    let members = wait.validate(self, execution, &handles)?;
                    rollback = execution.answer_origin(validated);
                    let declaration = wait.play_declaration(actor, &members);
                    wait.record(execution, members);
                    if let Some(declaration) = declaration {
                        processing::record_play_declaration(execution, declaration);
                    }
                    if let Some(payment) = wait.resolution_payment {
                        self.resolve_internal_payment(
                            execution,
                            &payment.costs,
                            payment.on_paid,
                            payment.receipt,
                            true,
                        )?;
                    }
                }
                (Wait::Discard(wait), Answer::Targets(handles)) => {
                    let members = wait.validate(self, execution, &handles)?;
                    rollback = execution.answer_origin(validated);
                    self.internal_discard_answer(execution, &wait, &members)?;
                }
                (
                    Wait::WardEntry {
                        reference: object,
                        search,
                        ..
                    },
                    Answer::WardEntry(acted),
                ) => {
                    rollback = execution.answer_origin(validated);
                    execution.ward_entries.push((object, acted));
                    if let Some(arrival) = search {
                        self.internal_search_arrival(execution, *arrival)?;
                    }
                }
                (Wait::OptionalCost, Answer::OptionalCost(accepted)) => {
                    rollback = execution.answer_origin(validated);
                    let declined_child = !accepted
                        && execution.nested.is_some()
                        && execution
                            .play
                            .as_deref()
                            .is_some_and(PlayState::required_head_pending);
                    if declined_child {
                        self.cancel_nested_card(execution, &published)?;
                    } else {
                        let handled = card::optional::accept(execution, actor, accepted)?;
                        if !handled {
                            card::exchange::accept(execution, actor, accepted)?;
                        }
                    }
                }
                (Wait::ResolutionPayment(payment), Answer::OptionalCost(accepted)) => {
                    rollback = execution.answer_origin(validated);
                    self.answer_resolution_payment(execution, payment, accepted)?;
                }
                (Wait::MaterialParameter(wait), Answer::CostMaterials(handles)) => {
                    let members = wait.validate(&handles)?;
                    rollback = execution.answer_origin(validated);
                    let declaration = wait.play_declaration(actor, &members);
                    wait.bind(execution, members);
                    if let Some(declaration) = declaration {
                        processing::record_play_declaration(execution, declaration);
                    }
                }
                (Wait::ExchangeRoute { affordable, .. }, Answer::Integer(route)) => {
                    let index = usize::try_from(route.0).map_err(invalid)?;
                    if !affordable.contains(&index) {
                        return Err(invalid("unavailable exchange route"));
                    }
                    rollback = execution.answer_origin(validated);
                    card::exchange::choose_route(execution, index)?;
                    processing::record_play_declaration(
                        execution,
                        PlayDeclaration::ExchangeRoute {
                            player: actor,
                            decision: token.decision,
                            route,
                        },
                    );
                }
                (Wait::CostMaterials(wait), Answer::CostMaterials(handles)) => {
                    let members = wait.validate(&handles)?;
                    rollback = execution.answer_origin(validated);
                    let declaration = wait.play_declaration(actor, &members);
                    card::exchange::select(execution, members)?;
                    processing::record_play_declaration(execution, declaration);
                }
                (Wait::TriggerQuota { count }, Answer::TriggerQuota(handle))
                    if usize::try_from(handle)
                        .is_ok_and(|handle| handle > 0 && handle <= count) =>
                {
                    rollback = execution.answer_origin(validated);
                    self.internal_quota_answer(handle)?;
                }
                (Wait::RecipientTargets(wait), Answer::Targets(handles)) => {
                    let members = wait.validate(&handles)?;
                    rollback = execution.answer_origin(validated);
                    let declaration = wait.play_declaration(actor, &members);
                    execution.slots.insert(
                        wait.binding.key(),
                        Slot::Recipients {
                            members,
                            characteristics: wait.characteristics,
                        },
                    );
                    if let Some(declaration) = declaration {
                        processing::record_play_declaration(execution, declaration);
                    }
                }
                (Wait::Targets(wait), Answer::TargetsWithRoles { targets, roles }) => {
                    let (objects, answers) = wait.validate_roles(&targets, &roles)?;
                    rollback = execution.answer_origin(validated);
                    execution.bind_target_roles(&wait, &answers);
                    Self::internal_target_answer(execution, &wait, actor, objects, answers)?;
                }
                (Wait::Targets(wait), Answer::Targets(handles)) => {
                    let objects = wait.validate(&handles)?;
                    rollback = execution.answer_origin(validated);
                    Self::internal_target_answer(execution, &wait, actor, objects, Vec::new())?;
                }
                (Wait::ResolutionTargets(wait), Answer::TargetsWithRoles { targets, roles }) => {
                    let (objects, answers) = wait.validate_roles(&targets, &roles)?;
                    wait.check_advance_current(self, execution, &objects)?;
                    rollback = execution.answer_origin(validated);
                    execution.bind_target_roles(&wait, &answers);
                    execution.bind_targets(&wait, objects);
                }
                (Wait::ResolutionTargets(wait), Answer::Targets(handles)) => {
                    let objects = wait.validate(&handles)?;
                    wait.check_advance_current(self, execution, &objects)?;
                    rollback = execution.answer_origin(validated);
                    execution.bind_targets(&wait, objects);
                }
                (Wait::Dice(wait), Answer::Integer(number)) if number.0 <= 1 => {
                    rollback = execution.answer_origin(validated);
                    self.internal_dice_answer(execution, *wait, number.0 == 1)?;
                }
                (Wait::Alternative(wait), Answer::Modes(modes)) => {
                    let body = wait.validate(&modes)?;
                    rollback = execution.answer_origin(validated);
                    execution.prepend(body);
                }
                (
                    Wait::May {
                        body,
                        binding,
                        receipt,
                    },
                    Answer::Integer(number),
                ) if number.0 <= 1 => {
                    rollback = execution.answer_origin(validated);
                    execution.slots.insert(binding.key(), Slot::Natural(number));
                    execution
                        .receipts
                        .insert(receipt, InstructionOutcome::Optional(number.0 == 1));
                    if number.0 == 1 {
                        execution.prepend(body);
                    }
                }
                (Wait::TokenCapacity(wait), Answer::TokenCapacity(handle)) => {
                    let prints = wait.validate(handle)?;
                    rollback = execution.answer_origin(validated);
                    self.internal_token_capacity_answer(execution, &wait, &prints)?;
                }
                (Wait::TokenAllocation(wait), Answer::TokenCapacity(handle)) => {
                    let index = wait.validate(handle)?;
                    rollback = execution.answer_origin(validated);
                    self.internal_token_allocation_answer(execution, &wait, index)?;
                }
                (Wait::TransformTemplates(wait), Answer::TokenCapacity(handle)) => {
                    let prints = wait.validate(handle)?;
                    rollback = execution.answer_origin(validated);
                    self.internal_transform_answer(execution, *wait, prints)?;
                }
                (Wait::MovementCapacity(wait), Answer::SearchPartition(handles)) => {
                    let chosen = wait.validate(&handles)?;
                    rollback = execution.answer_origin(validated);
                    self.internal_movement_capacity_answer(execution, &wait, chosen)?;
                }
                (Wait::Modes(wait), Answer::Modes(modes)) => {
                    if !wait.chosen.accepts_answer(wait.count, &modes) {
                        return Err(invalid("invalid mode selection"));
                    }
                    rollback = execution.answer_origin(validated);
                    processing::record_modes(execution, actor, &wait.chosen, &modes)?;
                    execution
                        .play
                        .as_mut()
                        .ok_or_else(|| invalid("missing play context"))?
                        .chosen
                        .insert(wait.chosen.id, modes);
                }
                (Wait::Distribution(wait), Answer::Distribution(shares)) => {
                    let allocation = execution.distribution_answer(&wait, &shares)?;
                    rollback = execution.answer_origin(validated);
                    Self::internal_play_distribution_captures(execution, wait.producer_decision())?;
                    if let Some(declaration) = wait.play_declaration(actor, allocation) {
                        processing::record_play_declaration(execution, declaration);
                    }
                }
                (Wait::Drive(wait), Answer::DriveTrigger { accept, target }) => {
                    let selected = wait.validate(accept, target)?;
                    *validated = true;
                    self.internal_drive_answer(execution, *wait, accept, selected)?;
                }
                (Wait::DamageReplacements(wait), Answer::Order(handles)) => {
                    let ordered = wait.validate(&handles)?;
                    rollback = execution.answer_origin(validated);
                    self.continue_damage(execution, *wait, Some(ordered))?;
                }
                (Wait::Order(wait), Answer::Order(handles)) => {
                    let ordered = wait.validate(&handles)?;
                    rollback = execution.answer_origin(validated);
                    self.internal_order_answer(execution, &wait, ordered)?;
                }
                (Wait::Search(wait), Answer::Search(answer)) => {
                    let found = self.internal_search_validate(execution, &wait, answer)?;
                    rollback = execution.answer_origin(validated);
                    self.internal_search_answer(execution, &wait, found)?;
                }
                (Wait::SearchPartition(wait), Answer::SearchPartition(handles)) => {
                    let cards =
                        self.internal_search_partition_validate(execution, &wait, &handles)?;
                    rollback = execution.answer_origin(validated);
                    self.internal_search_partition_answer(execution, &wait, cards)?;
                }
                (Wait::SearchReplacement(wait), Answer::SearchReplacement(answer)) => {
                    rollback = execution.answer_origin(validated);
                    self.internal_search_replacement_answer(execution, &wait, answer)?;
                }
                (
                    Wait::Integer {
                        binding,
                        bounds,
                        declaration,
                        source,
                        ..
                    },
                    Answer::Integer(number),
                ) if contains(bounds, number) => {
                    rollback = execution.answer_origin(validated);
                    binding.assign(execution, number)?;
                    match declaration {
                        Some(receipt) => {
                            execution
                                .receipts
                                .insert(receipt, InstructionOutcome::Declared(number));
                            processing::record_number_declaration(self, execution, actor, number);
                        }
                        None if source == IntegerSource::XCost => {
                            processing::record_x(execution, actor, number);
                        }
                        None => {}
                    }
                }
                (
                    Wait::Draw {
                        instruction,
                        player,
                        requested,
                        mut actual,
                        remaining,
                    },
                    Answer::Stepwise(answer),
                ) => {
                    rollback = execution.answer_origin(validated);
                    if answer == StepwiseAnswer::Continue {
                        actual.0 = actual
                            .0
                            .checked_add(u64::from(self.internal_draw(
                                execution,
                                &instruction,
                                player,
                                Nat(actual.0.saturating_add(1)),
                            )?))
                            .ok_or_else(|| invalid("draw outcome overflow"))?;
                        if remaining > 1 {
                            self.internal_draw_wait(
                                execution,
                                instruction,
                                player,
                                requested,
                                actual,
                                remaining.saturating_sub(1),
                            )?;
                        } else {
                            execution.receipts.insert(
                                instruction.receipt,
                                InstructionOutcome::Cards(CardQuantityOutcome {
                                    requested,
                                    actual,
                                }),
                            );
                        }
                    } else {
                        execution.receipts.insert(
                            instruction.receipt,
                            InstructionOutcome::Cards(CardQuantityOutcome { requested, actual }),
                        );
                    }
                }
                _ => return Err(invalid("answer is outside the internal domain")),
            }
            processing::capture_declarations(self, execution);
            self.internal_run(execution, &published)?;
            execution.origin = rollback.take();
            let progress = execution.progress();
            if !progress.complete && !execution.terminated {
                processing::disclose_source(self, execution);
                self.typed = Some(continuation);
            }
            Ok(progress)
        })();
        if result.is_err() && !probing {
            match (rollback, before) {
                (Some(origin), _) => {
                    self.raise_ir_epoch(epoch);
                    self.restore_play_origin(Arc::unwrap_or_clone(origin), published, concealed)?;
                }
                (None, Some(before)) => *self = before,
                (None, None) => self.typed = typed,
            }
        }
        result
    }

    /// A concealed declaration's origin shares its stop's input across reads.
    pub(super) fn into_origin(mut self, stop: StopInputs) -> Arc<Self> {
        self.player_inputs = InputCache::origin(stop);
        Arc::new(self)
    }

    /// Return a play to the state it started from, keeping what was already published. Other
    /// seats than the controller of a `concealed` declaration keep only what they knew at origin.
    pub(super) fn restore_play_origin(
        &mut self,
        mut origin: Self,
        published: PublishedKnowledge,
        concealed: Option<PlayerId>,
    ) -> Result<()> {
        // The restored position moves on, so the input read at the origin no longer holds.
        origin.player_inputs = InputCache::default();
        let published = match concealed {
            Some(controller) => published.concealing(seat_name(controller)?, &origin),
            None => published,
        };
        let epoch = self.state.ir_epoch.value();
        self.restore_player_state(origin, &published)?;
        // An externally observed token must never become live again after rollback.
        self.raise_ir_epoch(epoch);
        self.refresh_internal_quick()
    }

    /// Inspect the actor's question; dice reroll results are public to both players.
    #[must_use]
    pub fn internal_decision(&self, view: View) -> Option<DecisionView> {
        let question = self
            .typed
            .as_ref()
            .and_then(|execution| execution.waiting.as_ref().map(|(question, _)| question))
            .or_else(|| {
                self.card_runtime
                    .control
                    .question
                    .as_ref()
                    .map(|(question, _)| question)
            });
        let Some(question) = question else {
            let quick = self.card_runtime.control.quick.as_ref()?;
            return view
                .player()
                .is_none_or(|seat| seat == seat_name(quick.view.actor).unwrap_or_default())
                .then(|| quick.full_view().ok())
                .flatten();
        };
        (matches!(question.domain, InputDomain::DiceReroll { .. })
            || view
                .player()
                .is_none_or(|seat| seat == seat_name(question.actor).unwrap_or_default()))
        .then(|| question.clone())
    }

    pub(super) fn internal_decision_packet(&self, view: View) -> Value {
        self.internal_decision(view).map_or(Value::Null, |question| {
            let domain = match question.domain {
                InputDomain::Abilities(options) => json!({"kind":"abilities","options":options.iter().map(|option| json!({"handle":option.handle,"card":option.source_card,"line":option.source_line,"section":option.source_section})).collect::<Vec<_>>()}),
                InputDomain::WardEntry { card, name, zone, position } => json!({"kind":"ward-entry","card":card,"name":name,"zone":zone,"position":position}),
                InputDomain::Quick { window, options } => card::quick::packet(window, &options),
                InputDomain::TriggerQuota(domain) => json!({"kind":"trigger-quota","candidates":domain.candidates.iter().map(|option| json!({"handle":option.handle,"card":option.card,"line":option.line,"event":option.event})).collect::<Vec<_>>(),"earlier":domain.earlier.iter().map(|selection| json!({"actor":selection.actor.seat,"card":selection.occurrence.card,"line":selection.occurrence.line,"event":selection.occurrence.event})).collect::<Vec<_>>()}),
                InputDomain::Targets(domain) => card::selection::packet(&domain),
                InputDomain::TokenCapacity { choices } => json!({"kind":"token-capacity","choices":choices}),
                InputDomain::Modes { modes, cardinality, count } => json!({"kind":"modes","modes":modes.iter().map(|id| id.0).collect::<Vec<_>>(),"minimum":cardinality.minimum.0,"maximum":cardinality.maximum.map(|n| n.0),"count":count.0}),
                InputDomain::Pending(options) => json!({"kind":"pending","options":options.iter().map(|option| json!({"handle":option.handle,"card":option.card,"line":option.line,"event":option.event})).collect::<Vec<_>>()}),
                InputDomain::ResourceEntryPayment { materials, ep_allowed } => { let mut packet = card::selection::packet(&materials); packet["kind"] = json!("resource-entry-payment"); packet["ep_allowed"] = json!(ep_allowed); packet },
                InputDomain::OptionalCost => json!({"kind":"optional-cost","options":["accept","decline"]}),
                InputDomain::CostMaterials(domain) => { let mut packet = card::selection::packet(&domain); packet["kind"] = json!("cost-materials"); packet },
                InputDomain::BeforeDraw => json!({"kind":"before-draw"}),
                InputDomain::DiceReroll { value, remaining } => json!({"kind":"dice_reroll","value":value.0,"remaining":remaining.0}),
                InputDomain::Integer(bounds) => json!({"kind":"integer","minimum":bounds.minimum.0,"maximum":bounds.maximum.map(|value| value.0)}),
                InputDomain::DriveTrigger {icon, targets} => json!({"kind":"drive-trigger","icon":drive::icon_name(icon),"targets":targets.iter().map(|card| json!({"handle":card.handle,"card":card.card,"name":card.name})).collect::<Vec<_>>()}),
                InputDomain::DamageReplacements(options) => json!({"kind":"damage-replacements","options":options.iter().map(|option| json!({"handle":option.handle,"card":option.card,"name":option.name,"line":option.line})).collect::<Vec<_>>()}),
                InputDomain::Order(cards) => json!({"kind":"order","cards":cards.iter().map(|card| json!({"handle":card.handle,"card":card.card,"name":card.name})).collect::<Vec<_>>()}),
                InputDomain::Search(domain) => search::packet(&domain),
                InputDomain::SearchPartition(domain) => json!({"kind":"search-partition","cards":domain.cards.iter().map(ordering::card_packet).collect::<Vec<_>>(),"minimum":domain.cardinality.minimum.0,"maximum":domain.cardinality.maximum.map(|value| value.0)}),
                InputDomain::Distribution(domain) => allocation::packet(&domain),
                InputDomain::SearchReplacement => json!({"kind":"search-replacement","options":["original","replacement"]}),
                InputDomain::DeclareName(names) => json!({"kind":"declare-name","options":names}),
            };
            json!({"by":seat_name(question.actor).unwrap_or_default(),"execution":question.token.execution.0,"decision":question.token.decision.0,"epoch":question.token.epoch,"domain":domain})
        })
    }

    fn internal_identities(&mut self) -> Result<ObjectIdentities> {
        if !self
            .state
            .ir_objects
            .numbered(&self.state.objects, self.state.next_ir_object)?
        {
            let state = &mut *self.state;
            state
                .ir_objects
                .assign(&state.objects, &mut state.next_ir_object)?;
        }
        Ok(ObjectIdentities::Numbered(self.state.ir_objects.clone()))
    }

    /// What `internal_identities` would return, numbering a private copy instead of this game.
    fn current_identities(&self) -> Result<ObjectIdentities> {
        let mut numbers = self.state.ir_objects.clone();
        let mut next = self.state.next_ir_object;
        numbers.assign(&self.state.objects, &mut next)?;
        Ok(ObjectIdentities::Numbered(numbers))
    }

    fn internal_context(&self, context: &Context) -> Result<()> {
        seat_name(context.controller)?;
        let source = self.object(&context.source)?;
        if source.generation != context.generation.0
            || source.controller != seat_name(context.controller)?
        {
            return Err(invalid(
                "source context does not match its current generation/controller",
            ));
        }
        if self.typed.is_some()
            || self.card_runtime.control.checkpoint.is_some()
            || self.card_runtime.has_pending()
            || self.card_runtime.control.quick.is_some()
            || self.state.game.is_some()
            || self.state.flow.opening().is_some()
        {
            return Err(unsupported("busy or unsupported execution context"));
        }
        self.check_internal_fixture()
    }

    pub(in crate::game) fn check_internal_fixture(&self) -> Result<()> {
        // With a loaded runtime, page proofs vouch for objects without fixture state.
        if !self.card_runtime.is_empty()
            && self
                .state
                .objects
                .unproven_fixtures(self.card_runtime.definitions())
                .filter(|object| self.needs_validation(object))
                .all(|object| self.check_fixture_object(object).is_ok())
        {
            return Ok(());
        }
        // Rescan in key order, so a failure is reported for the same object.
        for object in self.objects_to_validate() {
            self.check_fixture_object(object)?;
        }
        Ok(())
    }

    fn check_fixture_object(&self, object: &Object) -> Result<()> {
        if self.card_runtime.is_empty() && !object.state.is(Flag::Silenced) {
            let source = self.information_source(&object.id)?;
            if !self.treasure_abilities_inactive(&object.id)?
                && !self.internal_evolution_resource(&source.id)?
            {
                self.catalog.require_fixture_card(&source.card)?;
            }
        }
        if self.is_object_printing_loaded(object)
            && !self.internal_resource_links_valid(&object.id)?
        {
            return Err(unsupported(
                "current holder carries unadmitted resource links",
            ));
        }
        if (self.card_runtime.is_empty() && !self.setup_keywords(&object.id)?.is_empty())
            || (self.is_object_printing_loaded(object)
                && !object.state.fixture_keywords().is_empty())
        {
            return Err(unsupported("fixture carries unadmitted keywords"));
        }
        Ok(())
    }

    fn internal_run(
        &mut self,
        execution: &mut Execution,
        published: &PublishedKnowledge,
    ) -> Result<()> {
        loop {
            match self.internal_run_current(execution) {
                // Resuming the parent would hide the failed payment from the declaration probe.
                Err(EngineFailure::IllegalPlay(_))
                    if !execution.probing_declaration()
                        && execution
                            .nested
                            .as_ref()
                            .is_some_and(|nested| !nested.committed) =>
                {
                    self.cancel_nested_card(execution, published)?;
                }
                result => return result,
            }
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Every runnable node kind is dispatched from one execution loop."
    )]
    fn internal_run_current(&mut self, execution: &mut Execution) -> Result<()> {
        while execution.waiting.is_none() {
            if self.state.game.is_some() {
                execution.terminated = true;
                execution.todo.clear();
                execution.procedures.clear();
                execution.question_stage = None;
                self.internal_terminal_cleanup();
                return Ok(());
            }
            if execution.play.is_some() {
                self.internal_play_parameters(execution)?;
                if execution.probing_declaration() {
                    return Ok(());
                }
                if execution.waiting.is_some() {
                    break;
                }
            }
            self.internal_reveal_expiry(execution, false);
            if self.internal_quota_wait(execution)? {
                break;
            }
            let Some(node) = processing::next_node(execution)? else {
                if self.finish_internal_execution(execution)? {
                    continue;
                }
                return Ok(());
            };
            match node {
                Node::Control {
                    control: control @ Control::Pay { .. },
                } => self.begin_internal_payment(execution, control)?,
                Node::Control {
                    control: control @ Control::May { .. },
                } => {
                    self.internal_may(execution, control)?;
                }
                Node::Control {
                    control:
                        control @ Control::Mode {
                            choice_kind: ModeChoiceKind::ResolutionAlternative,
                            ..
                        },
                } => self.internal_alternative(execution, control)?,
                Node::Control {
                    control: control @ Control::Simultaneous { .. },
                } => {
                    let previous = self.card_runtime.control.active_source;
                    self.card_runtime.control_mut().active_source = execution.ability;
                    let result = self.internal_mixed_ex(execution, &control);
                    self.card_runtime.control_mut().active_source = previous;
                    result?;
                }
                Node::Control {
                    control: control @ Control::EachPlayer { .. },
                } => self.internal_player_stage(execution, &control)?,
                Node::Control {
                    control: control @ Control::Repeat { .. },
                } => self.internal_repeat_control(execution, control)?,
                Node::Control {
                    control: Control::Sequence { body },
                } => execution.prepend(body),
                Node::Control {
                    control:
                        Control::If {
                            condition,
                            then_body,
                            else_body,
                        },
                } => {
                    let selected = if execution.boolean(self, &condition)?.0 {
                        Some(then_body)
                    } else {
                        else_body
                    };
                    if let Some(body) = selected {
                        execution.prepend(body);
                    }
                }
                Node::Control {
                    control: control @ Control::EachObject { .. },
                } => self.internal_object_iteration(execution, control)?,
                Node::Control {
                    control:
                        Control::Match {
                            recipients,
                            leader,
                            leader_body,
                            follower,
                            follower_body,
                        },
                } => self.internal_by_kind(
                    execution,
                    recipients,
                    (leader, leader_body),
                    (follower, follower_body),
                )?,
                Node::Capture { capture } => execution.capture(self, &capture)?,
                Node::Decision { decision } => self.internal_decision_step(execution, &decision)?,
                Node::Instruction { instruction } => {
                    self.internal_instruction(execution, instruction)?;
                }
                Node::Control { .. } => return Err(unsupported("control")),
            }
        }
        self.internal_reveal_expiry(execution, false);
        Ok(())
    }

    fn finish_internal_execution(&mut self, execution: &mut Execution) -> Result<bool> {
        self.internal_reveal_expiry(execution, true);
        if execution.field_entry {
            self.internal_field_card_finish(execution)?;
            return Ok(execution.waiting.is_none() && Self::finish_nested_card(execution));
        }
        self.internal_spell_cleanup(execution)?;
        self.internal_numeric_cleanup()?;
        self.internal_numeric_end_resolution(execution.id)?;
        self.internal_preventions_end_resolution(execution.id);
        if execution.spell {
            let frame = execution.frame();
            let player_source = self.player_source_before(&frame.source, frame.source_generation);
            let group = self.group();
            let player_step = self.emit(
                &RuleEvent::Resolve {
                    object: &execution.context.source,
                },
                &execution.frame().cause,
                group,
            );
            self.player_subject_after(&player_step, player_source);
            self.player_step_actor(&player_step, &frame.controller);
        }
        self.internal_fused_events(execution)?;
        let resolved = if execution.spell {
            let (object, controller) = execution
                .facts
                .iter()
                .rev()
                .find_map(|fact| match fact {
                    Fact::CardPlayed {
                        execution: id,
                        object,
                        controller,
                    } if *id == execution.id => Some((*object, *controller)),
                    _ => None,
                })
                .ok_or_else(|| invalid("missing played spell"))?;
            Some(Fact::CardResolved {
                execution: execution.id,
                object,
                controller,
            })
        } else {
            execution.ability.map(|source| Fact::AbilityResolved {
                execution: execution.id,
                source,
            })
        };
        match resolved {
            Some(resolved) => {
                if execution.nested.is_none() {
                    self.card_runtime.control_mut().checkpoint = Some(execution.id);
                }
                execution.record_fact(self, resolved);
            }
            None => {
                if execution.nested.is_none() {
                    self.checks()?;
                }
            }
        }
        Ok(Self::finish_nested_card(execution))
    }

    fn internal_object_iteration(
        &mut self,
        execution: &mut Execution,
        control: Control,
    ) -> Result<()> {
        if counters::iteration(&control).is_some() {
            self.internal_counter_iteration(execution, &control)
        } else {
            self.internal_effect_evolution_iteration(execution, control)
        }
    }

    fn internal_decision_step(
        &mut self,
        execution: &mut Execution,
        decision: &Decision,
    ) -> Result<()> {
        match &decision.domain {
            ChoiceDomain::Abilities { .. } => self.internal_ability_choice(execution, decision),
            ChoiceDomain::Distribution { .. } => self.internal_distribution(execution, decision),
            ChoiceDomain::Objects { .. } => self.internal_resolution_target(execution, decision),
            ChoiceDomain::Recipients { .. } => {
                self.internal_resolution_recipient(execution, decision)
            }
            ChoiceDomain::Integer {
                cardinality,
                binding,
            } => {
                let actor = execution.player(self, &decision.actor)?;
                self.internal_wait(
                    execution,
                    decision.id,
                    actor,
                    InputDomain::Integer(*cardinality),
                    Wait::Integer {
                        binding: declaration::NumberBinding::Natural(*binding),
                        bounds: *cardinality,
                        // Generic effect integers stay unprojected until their wire use is defined.
                        // NumberDeclaration is reserved for explicit declaration instructions.
                        source: IntegerSource::Other,
                        purpose: player::purpose(&decision.kind),
                        declaration: None,
                    },
                )
            }
            _ => Err(unsupported("decision domain")),
        }
    }

    fn internal_wait(
        &mut self,
        execution: &mut Execution,
        decision: DecisionId,
        actor: PlayerId,
        domain: InputDomain,
        wait: Wait,
    ) -> Result<()> {
        self.take_ir_epoch("IR epoch exhausted")?;
        let token = DecisionToken {
            execution: execution.id,
            decision,
            epoch: self.state.ir_epoch.value(),
        };
        // Unrecorded producers must not inherit a preceding question's phase.
        execution.question_stage = None;
        execution.waiting = Some((
            DecisionView {
                token,
                actor,
                domain,
            },
            wait,
        ));
        Ok(())
    }

    fn internal_draw_wait(
        &mut self,
        execution: &mut Execution,
        instruction: Box<Instruction>,
        player: PlayerId,
        requested: Int,
        actual: Nat,
        remaining: u64,
    ) -> Result<()> {
        let Action::Draw {
            mode: StepwiseMode::UpToStepwise { decision },
            ..
        } = &instruction.action
        else {
            return Err(unsupported("draw continuation"));
        };
        self.internal_wait(
            execution,
            decision.id,
            player,
            InputDomain::BeforeDraw,
            Wait::Draw {
                instruction,
                player,
                requested,
                actual,
                remaining,
            },
        )
    }

    fn internal_instruction_boundary(
        &mut self,
        execution: &mut Execution,
        action: impl FnOnce(&mut Self, &mut Execution) -> Result<()>,
    ) -> Result<()> {
        self.take_ir_epoch("IR epoch exhausted")?;
        let previous = self.card_runtime.control.active_source;
        self.card_runtime.control_mut().active_source = execution.ability;
        let result = action(self, execution);
        self.card_runtime.control_mut().active_source = previous;
        result
    }

    fn internal_instruction(
        &mut self,
        execution: &mut Execution,
        instruction: Box<Instruction>,
    ) -> Result<()> {
        self.internal_instruction_boundary(execution, |game, execution| {
            game.internal_instruction_action(execution, instruction)
        })
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Draw and uniform damage retain one atomic instruction boundary."
    )]
    fn internal_instruction_action(
        &mut self,
        execution: &mut Execution,
        instruction: Box<Instruction>,
    ) -> Result<()> {
        match &instruction.action {
            Action::GameResult { .. } => self.internal_game_result(execution, &instruction)?,
            Action::RedirectAttack { attacker, target } => {
                self.internal_attack_redirect(execution, *attacker, *target)?;
            }
            Action::CopyOriginal { objects } => {
                self.internal_copy_original(execution, objects)?;
            }
            Action::Transfer { .. } => self.internal_transfer(execution, &instruction)?,
            Action::ScheduleTurn { .. } => self.internal_schedule_turn(execution, &instruction)?,
            Action::PlayCard { .. } => self.internal_nested_card(execution, &instruction)?,
            Action::PlayAbility { .. } => self.internal_nested_ability(execution, &instruction)?,
            Action::RideDrive { .. } => self.internal_gain_drive(execution, &instruction)?,
            Action::MealRace { .. } => self.internal_race(execution, &instruction)?,
            Action::Evolve { .. } => self.internal_effect_evolve(execution, &instruction)?,
            Action::Token { .. } => self.internal_tokens(execution, &instruction)?,
            Action::LimitBreak { .. } => self.internal_limit_break(execution, &instruction)?,
            Action::Equip { .. } => self.internal_equip(execution, &instruction)?,
            Action::BoxPilot {
                mode: BoxPilotMode::Boxed { .. },
                ..
            } => self.internal_box(execution, &instruction)?,
            Action::BoxPilot { .. } => self.internal_pilot(execution, &instruction)?,
            Action::RemoveAbility { .. } => {
                self.internal_remove_abilities(execution, &instruction)?;
            }
            Action::Resource { .. } => self.internal_resource(execution, &instruction)?,
            Action::Counter { .. } => {
                self.internal_counter(execution, &instruction, false)?;
            }
            Action::Discard { .. } => self.internal_discard_wait(execution, instruction)?,
            Action::Life { .. } => self.internal_life(execution, &instruction)?,
            Action::Modify { .. } => self.internal_modify(execution, &instruction)?,
            Action::Grant { .. } => self.internal_grant(execution, &instruction)?,
            Action::Delay { .. } => self.internal_install_delay(execution, &instruction)?,
            Action::Reveal { objects } => {
                self.internal_reveal(execution, &instruction, objects)?;
            }
            Action::SummonRevealed { .. } => {
                self.internal_summon_revealed(execution, &instruction)?;
            }
            Action::Dice { .. } => self.internal_dice(execution, &instruction)?,
            Action::FlipUp { objects, .. } => {
                self.internal_flip_up(execution, &instruction, objects)?;
            }
            Action::Declare { .. } => self.internal_declare(execution, &instruction)?,
            Action::FlipDown { objects } => {
                self.internal_flip_down(execution, &instruction, objects)?;
            }
            Action::Random { .. } => self.internal_random_sample(execution, &instruction)?,
            Action::Shuffle { .. } => self.internal_shuffle(execution, &instruction)?,
            Action::Move { .. } if shuffle_shape::placement(&instruction.action).is_some() => {
                self.internal_shuffle_placement(execution, &instruction)?;
            }
            Action::Look { .. } => self.internal_look(execution, &instruction)?,
            Action::RevealUntil { .. } => self.internal_reveal_until(execution, &instruction)?,
            Action::Order { .. } => self.internal_order(execution, instruction)?,
            Action::DriveCheck { .. } => self.internal_drive(execution, instruction)?,
            Action::Draw {
                player,
                count,
                mode,
            } => {
                let player = execution.player(self, player)?;
                let requested = execution.integer(self, count)?;
                let limit = u64::try_from(requested.0.max(0)).map_err(invalid)?;
                if limit > 10_000 {
                    return Err(unsupported("draw request exceeds internal execution limit"));
                }
                if matches!(mode, StepwiseMode::UpToStepwise { .. }) && limit > 0 {
                    return self.internal_draw_wait(
                        execution,
                        instruction,
                        player,
                        requested,
                        Nat(0),
                        limit,
                    );
                }
                let mut actual = 0_u64;
                for ordinal in 1..=limit {
                    actual = actual
                        .checked_add(u64::from(self.internal_draw(
                            execution,
                            &instruction,
                            player,
                            Nat(ordinal),
                        )?))
                        .ok_or_else(|| invalid("draw outcome overflow"))?;
                }
                execution.receipts.insert(
                    instruction.receipt,
                    InstructionOutcome::Cards(CardQuantityOutcome {
                        requested,
                        actual: Nat(actual),
                    }),
                );
            }
            Action::Damage { .. } => self.internal_damage(execution, &instruction)?,
            Action::Move { objects, .. } if movement::cemetery_ex_move(&instruction.action) => {
                self.internal_cemetery_ex_move(execution, &instruction, objects)?;
            }
            Action::Move {
                objects,
                movement,
                reason,
            } => {
                self.internal_move(execution, &instruction, objects, Some((movement, *reason)))?;
            }
            Action::Search { .. } => return self.internal_search(execution, instruction),
            Action::Destroy { objects } => {
                self.internal_move(execution, &instruction, objects, None)?;
            }
            Action::Banish { objects } => self.internal_banish(execution, &instruction, objects)?,
            Action::Transform { .. } => self.internal_transform(execution, &instruction)?,
            Action::Posture { objects, posture } => {
                self.internal_posture(execution, &instruction, objects, *posture)?;
            }
            action @ Action::InstallEffect { .. } if phase_rules::projection(action).is_some() => {
                self.internal_install_phase_restriction(execution, &instruction)?;
            }
            Action::InstallEffect { effect, .. } if PlayerRule::from_effect(effect).is_some() => {
                self.internal_install_player_rule(execution, &instruction)?;
            }
            Action::InstallEffect { effect, .. }
                if matches!(effect.as_ref(), Effect::Continuous { .. }) =>
            {
                self.internal_install_continuous(execution, &instruction)?;
            }
            Action::InstallEffect { effect, .. }
                if matches!(effect.as_ref(), Effect::CostModifier { .. }) =>
            {
                self.internal_install_cost(execution, &instruction)?;
            }
            Action::InstallEffect { effect, .. }
                if matches!(
                    effect.as_ref(),
                    Effect::Permission {
                        action: ActionPattern::Stand { .. },
                        ..
                    }
                ) =>
            {
                self.internal_install_no_stand(execution, &instruction)?;
            }
            Action::InstallEffect { effect, .. }
                if matches!(effect.as_ref(), Effect::Replacement { .. }) =>
            {
                self.internal_install_prevention(execution, &instruction)?;
            }
            Action::InstallEffect { effect, .. }
                if matches!(
                    effect.as_ref(),
                    Effect::Permission {
                        action: ActionPattern::Attack { .. },
                        ..
                    }
                ) =>
            {
                self.internal_install_attack_restriction(execution, &instruction)?;
            }
            Action::InstallEffect { effect, .. }
                if matches!(
                    effect.as_ref(),
                    Effect::Permission {
                        action: ActionPattern::PlayAbility { .. },
                        ..
                    }
                ) =>
            {
                self.internal_install_ability_restriction(execution, &instruction)?;
            }
            Action::InstallEffect { effect, .. }
                if matches!(
                    effect.as_ref(),
                    Effect::Permission {
                        action: ActionPattern::PlayCard { .. },
                        ..
                    }
                ) =>
            {
                self.internal_install_banish_play(execution, &instruction)?;
            }
            Action::InstallEffect { subjects, .. } => {
                let InstallationSubjects::Objects { objects, .. } = subjects else {
                    return Err(unsupported("installation subjects"));
                };
                let objects = execution.objects(self, objects)?;
                execution.destroy_guards.extend(objects.iter().copied());
                execution
                    .receipts
                    .insert(instruction.receipt, InstructionOutcome::Installed(objects));
            }
            Action::Fusion { .. } => return Err(unsupported("instruction")),
        }
        Ok(())
    }

    fn internal_damage_arithmetic(&self, target: &str, amount: i64) -> Result<()> {
        // Check the arithmetic before applying the shared damage transition.
        let valid = if let Some(seat) = target.strip_suffix(".leader") {
            self.player(seat)?
                .leader
                .life()
                .unwrap_or_default()
                .checked_sub(amount)
                .is_some()
        } else {
            let object = self.object(target)?;
            object
                .state
                .number_or_zero(ObjectNumber::Hp)
                .checked_sub(amount)
                .is_some()
                && object
                    .state
                    .number_or_zero(ObjectNumber::Damage)
                    .checked_add(amount)
                    .is_some()
        };
        if !valid {
            return Err(invalid("damage state arithmetic overflow"));
        }
        Ok(())
    }

    fn internal_draw(
        &mut self,
        execution: &mut Execution,
        instruction: &Instruction,
        player: PlayerId,
        ordinal: Nat,
    ) -> Result<bool> {
        let Some(event) = self.internal_draw_card(execution, instruction, player, ordinal)? else {
            return Ok(false);
        };
        self.internal_draw_event(event, execution)?;
        execution.record_fact(self, Fact::Draw(event));
        Ok(true)
    }

    fn internal_draw_card(
        &mut self,
        execution: &Execution,
        instruction: &Instruction,
        player: PlayerId,
        ordinal: Nat,
    ) -> Result<Option<DrawEvent>> {
        let seat = seat_name(player)?;
        if let Some(id) = self.zone_ids(seat, "deck").next()
            && self.object(id)?.generation == u64::MAX
        {
            return Err(invalid("draw generation exhausted"));
        }
        let player_mark = self.player_event_mark();
        let Some(id) = self.draw(
            seat,
            &execution.frame(),
            super::player::events::MovementMethod::Effect(MoveMethod::Draw),
        )?
        else {
            return Ok(None);
        };
        // Historical identity may remain known; it must not locate the new private slot.
        let state = &mut *self.state;
        for (viewer, knowledge) in state.knowledge.iter_mut() {
            if viewer.name() != seat {
                knowledge.forget_location(&state.objects, &id);
            }
        }
        self.player_movement_private_hand(player_mark, from_ref(&id));
        let object = execution.reference(self, &id)?;
        Ok(Some(DrawEvent {
            player,
            object,
            ordinal,
            instruction: Some(instruction.id),
        }))
    }
}

impl Execution {
    const fn probing_declaration(&self) -> bool {
        matches!(self.declaration_mode, DeclarationMode::Probe)
    }

    fn token_plan(&self, instruction: &Instruction) -> Result<tokens::TokenPlan> {
        self.plan
            .as_ref()
            .ok_or_else(|| invalid("token execution has no admitted plan"))?
            .token(instruction)
            .cloned()
    }

    fn progress(&self) -> Progress {
        Progress {
            complete: !self.terminated && self.waiting.is_none() && self.todo.is_empty(),
            receipts: self.receipts.clone(),
            facts: self.facts.to_vec(),
        }
    }
    fn prepend(&mut self, program: Program) {
        for step in program.steps.into_iter().rev() {
            self.todo.push_front(step.node.into());
        }
    }
    fn frame(&self) -> Frame {
        Frame {
            source: self.context.source.clone(),
            source_generation: Some(self.context.generation.0),
            controller: seat_name(self.context.controller)
                .unwrap_or_default()
                .to_owned(),
            cause: EventCause::Execution(self.id),
            ..Frame::default()
        }
    }

    fn record_notice(
        &self,
        game: &mut Game,
        audience: &[Viewer],
        kind: NoticeKind,
        ids: &[String],
    ) -> Result<()> {
        game.record_battle_notice(audience, kind, ids, |game, viewer| {
            self.source_information
                .as_ref()?
                .origin()
                .observed(game, viewer)
        })
    }
    fn object_id(&self, object: ObjectRef) -> Result<&str> {
        self.ids
            .get(object.id)
            .ok_or_else(|| invalid("unknown internal object identity"))
    }
    fn physical_object<'game>(
        &self,
        game: &'game Game,
        reference: ObjectRef,
    ) -> Result<&'game Object> {
        if let Some(object) = self.ids.object(&game.state.objects, reference.id) {
            return Ok(object);
        }
        Err(invalid(format!(
            "unknown object: {}",
            self.object_id(reference)?
        )))
    }

    fn reference(&self, game: &Game, id: impl Locate) -> Result<ObjectRef> {
        let slot = game.locate(id)?;
        let object = game.object(slot)?;
        let number = self
            .ids
            .number(game.slot_id(slot)?)
            .ok_or_else(|| invalid("unregistered internal object identity"))?;
        Ok(ObjectRef {
            id: number,
            generation: Generation(object.generation),
        })
    }
}

fn contains(bounds: Cardinality, value: Nat) -> bool {
    value.0 >= bounds.minimum.0 && bounds.maximum.is_none_or(|maximum| value.0 <= maximum.0)
}
fn seat_name(player: PlayerId) -> Result<&'static str> {
    match player.seat {
        1 => Ok("P1"),
        2 => Ok("P2"),
        _ => Err(invalid("internal player must be seat 1 or 2")),
    }
}
fn player_id(seat: &str) -> Result<PlayerId> {
    match seat {
        "P1" => Ok(PlayerId { seat: 1 }),
        "P2" => Ok(PlayerId { seat: 2 }),
        _ => Err(invalid("invalid authoritative player")),
    }
}
fn unsupported(shape: &str) -> EngineFailure {
    EngineFailure::Unsupported(format!("internal D1 does not support {shape}"))
}
