//! Internal structural invariants for lowered IR, Quick procedures and checked Rust test fixtures.

use super::{
    AbilityChoiceKind, AbilityOperand, AbilityOrigin, AbilitySource, AbilityTriggerPolicy, Action,
    Arithmetic, BatchOutcome, Binding, Bool, BoolRead, Capture, CaptureTime, CardQuantityOutcome,
    Cardinality, Control, CounterOperation, CounterQuantityOutcome, Declaration, DiceOperation,
    Expr, FlipOutcome, Holder, Instruction, InstructionBatch, InstructionContext, InstructionId,
    Int, IntFrozen, IntOperation, IntRead, IterationCheck, Located, LookOutcome, MeasuredReceipt,
    MeasuredReceiptList, Nat, NatFrozen, NatOperation, NatRead, Node, ObjectOperand, ObjectReceipt,
    ObjectReceiptList, ObjectRef, ObjectView, PlayerRef, PlayerRelation, PlayerSet, Predicate,
    Program, ReceiptExport, ReceiptId, ReceiptList, ReceiptLocation, ReceiptReference,
    RecipientSet, RepeatBody, ResourceOperation, ScopeId, SelectionView, Selector, SourceSpan,
    StepwiseMode, Termination,
};
use alloc::collections::{BTreeMap, BTreeSet};
use core::any::TypeId;
use core::error::Error;
use core::fmt;

mod advance_entry;
mod control;
mod decisions;
mod delayed;
mod entries;
mod events;
mod evolution;
mod exchange;
mod grant;
mod installation;
mod material_values;
mod modes;
mod movement;
mod prevention;
mod producers;
mod trigger_multiplicity;
mod values;
mod visibility;
pub use entries::{WellFormedCardProgram, WellFormedProcedure};

/// An owned internal program body whose supported shapes satisfy the structural invariants.
///
/// This is not capability admission, a checked ability, or permission to execute.
/// Neither mutable access nor a constructor bypassing validation is exposed.
/// ```compile_fail
/// use sve_engine::ir::{Program, ScopeId, WellFormedProgram};
/// let checked = WellFormedProgram { program: Program { scope: ScopeId(1), steps: vec![] } };
/// ```
/// ```compile_fail
/// use sve_engine::ir::WellFormedProgram;
/// fn mutate(checked: &mut WellFormedProgram) { checked.program().steps.clear(); }
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WellFormedProgram {
    program: Program,
}
impl WellFormedProgram {
    /// Check a constructed closed body in its own binding and receipt scope.
    ///
    /// # Errors
    /// Returns the first structural error, including shapes not yet checked.
    pub fn check(program: Program) -> Result<Self, WellFormedError> {
        let mut checker = Checker::new(program.scope);
        checker.program(&program)?;
        Ok(Self { program })
    }

    /// Inspect the exact immutable body that passed validation.
    #[must_use]
    pub const fn program(&self) -> &Program {
        &self.program
    }
}

/// Machine-readable structural failure, separate from capability availability.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WellFormedReason {
    /// A shape is rejected until its complete validation rules are implemented.
    UnsupportedShape,
    /// A lexical scope was declared twice.
    DuplicateScope,
    /// An instruction identity was declared twice, even on disjoint paths.
    DuplicateInstruction,
    /// A decision point was declared twice.
    DuplicateDecision,
    /// A decision is not in a supported input region.
    DecisionTiming,
    /// A payment step is not marked as a cost.
    ExpectedCost,
    /// A discard domain is not restricted to the payer's hand.
    InvalidDiscardDomain,
    /// An answer has inconsistent selection cardinalities.
    DecisionCardinality,
    /// A receipt identity was declared twice.
    DuplicateReceipt,
    /// A binding slot was declared twice, regardless of its Rust type.
    DuplicateBinding,
    /// A declaration names a different lexical scope.
    WrongScope,
    /// A binding does not dominate this use or is outside its local region.
    UnavailableBinding,
    /// A slot is referenced using a different type or capture/iteration category.
    BindingType,
    /// A result does not dominate this use.
    UnavailableReceipt,
    /// A typed receipt reference names a producer of another outcome type.
    ReceiptType,
    /// A repeat export is not a local result of its own body.
    InvalidExport,
    /// A prerequisite does not guard this instruction at its start.
    PreconditionTiming,
    /// A cost instruction is outside a payment transaction.
    CostOutsidePayment,
    /// A bounded selection has a minimum larger than its maximum.
    InvalidCardinality,
    /// An arithmetic operation has the wrong operand count.
    ArithmeticArity,
    /// A division has a statically invalid divisor.
    InvalidDivisor,
    /// A batch must contain at least one member.
    EmptyBatch,
    /// An ability or procedure has inconsistent entry metadata.
    InvalidEntry,
    /// A capture is not owned by the named entry or decision.
    CaptureTiming,
    /// Target roles cannot partition the selected set.
    InvalidRoles,
    /// A mode decision does not describe its printed modes and count.
    InvalidModes,
    /// An allocation does not belong to the damage instruction's recipient domain.
    DistributionRecipients,
    /// A movement has inconsistent destination, position, posture, or reason.
    InvalidMovement,
}

impl WellFormedReason {
    const fn code(self) -> &'static str {
        match self {
            Self::UnsupportedShape => "UnsupportedShape",
            Self::DuplicateScope => "DuplicateScope",
            Self::DuplicateInstruction => "DuplicateInstruction",
            Self::DuplicateDecision => "DuplicateDecision",
            Self::DecisionTiming => "DecisionTiming",
            Self::ExpectedCost => "ExpectedCost",
            Self::InvalidDiscardDomain => "InvalidDiscardDomain",
            Self::DecisionCardinality => "DecisionCardinality",
            Self::DuplicateReceipt => "DuplicateReceipt",
            Self::DuplicateBinding => "DuplicateBinding",
            Self::WrongScope => "WrongScope",
            Self::UnavailableBinding => "UnavailableBinding",
            Self::BindingType => "BindingType",
            Self::UnavailableReceipt => "UnavailableReceipt",
            Self::ReceiptType => "ReceiptType",
            Self::InvalidExport => "InvalidExport",
            Self::PreconditionTiming => "PreconditionTiming",
            Self::CostOutsidePayment => "CostOutsidePayment",
            Self::InvalidCardinality => "InvalidCardinality",
            Self::ArithmeticArity => "ArithmeticArity",
            Self::InvalidDivisor => "InvalidDivisor",
            Self::EmptyBatch => "EmptyBatch",
            Self::InvalidEntry => "InvalidEntry",
            Self::CaptureTiming => "CaptureTiming",
            Self::InvalidRoles => "InvalidRoles",
            Self::InvalidModes => "InvalidModes",
            Self::DistributionRecipients => "DistributionRecipients",
            Self::InvalidMovement => "InvalidMovement",
        }
    }
}

/// A structural diagnostic containing only coordinates, never expression values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WellFormedError {
    /// Stable validation stage, distinct from lowering and capability admission.
    pub stage: &'static str,
    /// Exact reason for rejecting this program.
    pub reason: WellFormedReason,
    /// Nearest located node's source coordinates, if any.
    pub source: Option<Box<SourceSpan>>,
    /// Path inside the internal body.
    pub ir_path: String,
}
impl fmt::Display for WellFormedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: {} at {}",
            self.stage,
            self.reason.code(),
            self.ir_path
        )
    }
}
impl Error for WellFormedError {}

type Checked = Result<(), WellFormedError>;
type Key = (ScopeId, u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BindingKind {
    Value,
    Capture,
    Iteration,
    Ability(AbilityChoiceKind),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Slot {
    value: TypeId,
    kind: BindingKind,
    /// Upper bound of an object choice, kept so later instructions can prove counts at load.
    maximum: Option<Nat>,
}
#[derive(Clone, Debug)]
struct Environment {
    scope: ScopeId,
    choices: bool,
    trigger: Option<super::EventSnapshotPolicy>,
    trigger_subject: Option<Expr<ObjectRef>>,
    trigger_events: BTreeSet<Key>,
    hand_exit_follow: BTreeSet<Key>,
    discard_source: Option<Key>,
    play_modes: bool,
    play_payments: Option<ScopeId>,
    evolution_form: Option<Binding<ObjectRef>>,
    effect_entry_subject: Option<Binding<ObjectRef>>,
    chooser: Option<PlayerRef>,
    private_choice: bool,
    choice_candidates: BTreeSet<Key>,
    destroyed_before: BTreeSet<Key>,
    distributions: BTreeMap<Key, RecipientSet>,
    access: BTreeMap<Key, super::Visibility>,
    /// Public answers naming at most one field or EX card for current board statistics.
    public_board_singles: BTreeSet<Key>,
    /// Public single targets from the field, EX area or cemetery lend their original cost.
    public_cost_singles: BTreeSet<Key>,
    /// Recipient choices of exactly one leader or follower, the only ones `by_kind` may narrow.
    single_recipients: BTreeSet<Key>,
    receipt_access: BTreeMap<ReceiptId, super::Visibility>,
    movement_before_access: BTreeMap<ReceiptId, super::Visibility>,
    bindings: BTreeMap<Key, Slot>,
    receipts: BTreeMap<ReceiptId, TypeId>,
    capture_times: BTreeMap<Key, CaptureTime>,
    field_act_materials: BTreeSet<Key>,
    field_materials: BTreeSet<Key>,
    cemetery_materials: BTreeSet<Key>,
    reveal_materials: BTreeSet<Key>,
    single_material_moves: BTreeSet<ReceiptId>,
    single_discards: BTreeSet<ReceiptId>,
    paid_counters: BTreeSet<ReceiptId>,
    name_payments: BTreeSet<ReceiptId>,
}
impl Environment {
    fn inherit_values(&mut self, other: &Self) {
        self.bindings.extend(other.bindings.clone());
        self.capture_times.extend(other.capture_times.clone());
        self.receipts.extend(other.receipts.clone());
        self.field_act_materials
            .extend(other.field_act_materials.iter().copied());
        self.field_materials
            .extend(other.field_materials.iter().copied());
        self.cemetery_materials
            .extend(other.cemetery_materials.iter().copied());
        self.reveal_materials
            .extend(other.reveal_materials.iter().copied());
        self.single_material_moves
            .extend(other.single_material_moves.iter().copied());
        self.single_discards
            .extend(other.single_discards.iter().copied());
        self.paid_counters
            .extend(other.paid_counters.iter().copied());
        self.name_payments
            .extend(other.name_payments.iter().copied());
        self.access.extend(other.access.clone());
        self.public_board_singles
            .extend(other.public_board_singles.iter().copied());
        self.public_cost_singles
            .extend(other.public_cost_singles.iter().copied());
        self.single_recipients
            .extend(other.single_recipients.iter().copied());
        self.receipt_access.extend(other.receipt_access.clone());
        self.movement_before_access
            .extend(other.movement_before_access.clone());
        self.distributions.extend(other.distributions.clone());
    }
}
#[derive(Clone)]
struct Checker {
    env: Environment,
    root: ScopeId,
    entry: bool,
    resolution_entry: Environment,
    play_entry: Option<Environment>,
    play_controller: Option<PlayerRef>,
    capture_time: Option<CaptureTime>,
    event_history: Option<super::EventSnapshotPolicy>,
    count_time: Option<super::SpellCountTime>,
    // Lives outside `Environment`, so no scope join can restore evidence a flip may have revoked.
    revoked: bool,
    scopes: BTreeSet<ScopeId>,
    ability_ids: BTreeSet<super::AbilityId>,
    effect_ids: BTreeSet<super::EffectDefinitionId>,
    bindings: BTreeSet<Key>,
    instructions: BTreeSet<InstructionId>,
    advance_spell_instruction: Option<InstructionId>,
    decisions: BTreeSet<super::DecisionId>,
    receipts: BTreeSet<ReceiptId>,
    source: Option<Box<SourceSpan>>,
    ability_source: Option<AbilitySource>,
    source_information_entry: bool,
    card_payments: BTreeMap<String, ReceiptId>,
    card_payment_body: Option<super::FaceId>,
    card_discards: BTreeMap<String, ReceiptId>,
    path: String,
}
impl Checker {
    fn new(scope: ScopeId) -> Self {
        let env = Environment {
            scope,
            choices: true,
            trigger: None,
            trigger_subject: None,
            trigger_events: BTreeSet::new(),
            hand_exit_follow: BTreeSet::new(),
            discard_source: None,
            play_modes: false,
            play_payments: None,
            evolution_form: None,
            effect_entry_subject: None,
            chooser: None,
            private_choice: false,
            choice_candidates: BTreeSet::new(),
            destroyed_before: BTreeSet::new(),
            distributions: BTreeMap::new(),
            access: BTreeMap::new(),
            public_board_singles: BTreeSet::new(),
            public_cost_singles: BTreeSet::new(),
            single_recipients: BTreeSet::new(),
            receipt_access: BTreeMap::new(),
            movement_before_access: BTreeMap::new(),
            bindings: BTreeMap::new(),
            receipts: BTreeMap::new(),
            capture_times: BTreeMap::new(),
            field_act_materials: BTreeSet::new(),
            field_materials: BTreeSet::new(),
            cemetery_materials: BTreeSet::new(),
            reveal_materials: BTreeSet::new(),
            single_material_moves: BTreeSet::new(),
            single_discards: BTreeSet::new(),
            paid_counters: BTreeSet::new(),
            name_payments: BTreeSet::new(),
        };
        Self {
            resolution_entry: env.clone(),
            env,
            root: scope,
            entry: true,
            play_entry: None,
            play_controller: None,
            capture_time: None,
            event_history: None,
            count_time: None,
            revoked: false,
            scopes: BTreeSet::new(),
            ability_ids: BTreeSet::new(),
            effect_ids: BTreeSet::new(),
            bindings: BTreeSet::new(),
            instructions: BTreeSet::new(),
            advance_spell_instruction: None,
            decisions: BTreeSet::new(),
            receipts: BTreeSet::new(),
            source: None,
            ability_source: None,
            source_information_entry: false,
            card_payments: BTreeMap::new(),
            card_discards: BTreeMap::new(),
            card_payment_body: None,
            path: String::new(),
        }
    }

    fn error(&self, reason: WellFormedReason) -> WellFormedError {
        WellFormedError {
            stage: "well-formed",
            reason,
            source: self.source.clone(),
            ir_path: self.path.clone(),
        }
    }

    fn reject(&self) -> Checked {
        Err(self.error(WellFormedReason::UnsupportedShape))
    }

    fn at<T>(
        &mut self,
        field: &str,
        check: impl FnOnce(&mut Self) -> Result<T, WellFormedError>,
    ) -> Result<T, WellFormedError> {
        let length = self.path.len();
        self.path.push('/');
        self.path.push_str(field);
        let result = check(self);
        self.path.truncate(length);
        result
    }

    fn located<T>(
        &mut self,
        value: &Located<T>,
        check: impl FnOnce(&mut Self, &T) -> Checked,
    ) -> Checked {
        let previous = self.source.replace(Box::new(value.source.clone()));
        let result = check(self, &value.node);
        self.source = previous;
        result
    }

    fn isolated(&mut self, check: impl FnOnce(&mut Self) -> Checked) -> Checked {
        let previous = self.env.clone();
        let result = check(self);
        self.env = previous;
        result
    }

    fn define<T>(&mut self, binding: Binding<T>, kind: BindingKind) -> Checked
    where
        T: 'static,
    {
        let key = binding.key();
        if key.0 != self.env.scope {
            return Err(self.error(WellFormedReason::WrongScope));
        }
        if !self.bindings.insert(key) {
            return Err(self.error(WellFormedReason::DuplicateBinding));
        }
        self.env.bindings.insert(
            key,
            Slot {
                value: TypeId::of::<T>(),
                kind,
                maximum: None,
            },
        );
        Ok(())
    }

    fn define_selection<T>(&mut self, binding: Binding<T>, maximum: Option<Nat>) -> Checked
    where
        T: 'static,
    {
        self.define(binding, BindingKind::Value)?;
        if let Some(slot) = self.env.bindings.get_mut(&binding.key()) {
            slot.maximum = maximum;
        }
        Ok(())
    }

    /// The most objects a selector can name, when the program proves a bound.
    fn selection_maximum(&self, selector: &Selector) -> Option<usize> {
        if let Selector::Objects { objects } = selector {
            return Some(objects.len());
        }
        let Selector::Bound { reference } = selector else {
            return None;
        };
        let Nat(maximum) = self.env.bindings.get(&reference.key())?.maximum?;
        usize::try_from(maximum).ok()
    }

    fn reference<T>(&self, binding: Binding<T>, kind: BindingKind) -> Checked
    where
        T: 'static,
    {
        match self.env.bindings.get(&binding.key()) {
            None => Err(self.error(WellFormedReason::UnavailableBinding)),
            Some(slot) if slot.value != TypeId::of::<T>() || slot.kind != kind => {
                Err(self.error(WellFormedReason::BindingType))
            }
            Some(_) => Ok(()),
        }
    }

    fn receipt<T>(&self, reference: &ReceiptReference<T>) -> Checked
    where
        T: 'static,
    {
        match reference.location() {
            ReceiptLocation::Local { id } => match self.env.receipts.get(id) {
                None => Err(self.error(WellFormedReason::UnavailableReceipt)),
                Some(value) if *value != TypeId::of::<T>() => {
                    Err(self.error(WellFormedReason::ReceiptType))
                }
                Some(_) => Ok(()),
            },
            ReceiptLocation::Iteration { binding } => {
                self.reference(*binding, BindingKind::Iteration)
            }
        }
    }

    fn produce(&mut self, id: ReceiptId, value: TypeId) -> Checked {
        if !self.receipts.insert(id) {
            return Err(self.error(WellFormedReason::DuplicateReceipt));
        }
        self.env.receipts.insert(id, value);
        Ok(())
    }

    fn program(&mut self, program: &Program) -> Checked {
        if !self.scopes.insert(program.scope) {
            return Err(self.error(WellFormedReason::DuplicateScope));
        }
        self.env.scope = program.scope;
        self.at("steps", |checker| checker.program_steps(program))
    }

    fn node(&mut self, node: &Node) -> Checked {
        let play_payment = matches!(
            node,
            Node::Control {
                control: Control::Pay {
                    at: super::PaymentTime::PlayParameter,
                    ..
                }
            }
        );
        if !play_payment {
            self.env.play_payments = None;
        }
        // Play-time payment finishes before resolution starts, so leading captures may follow it.
        if !play_payment && !matches!(node, Node::Capture { .. }) {
            self.entry = false;
        }
        let result = match node {
            Node::Instruction { instruction } => {
                self.at("instruction", |checker| checker.instruction(instruction))
            }
            Node::Control { control } => self.at("control", |checker| checker.control(control)),
            Node::Capture { capture } => self.at("capture", |checker| checker.capture(capture)),
            Node::Decision { decision } => {
                self.at("decision", |checker| checker.decision(decision))
            }
        };
        if play_payment {
            if let Node::Control {
                control: Control::Pay { costs, .. },
            } = node
            {
                self.retire_reveal_materials(costs);
            }
            self.resolution_entry = self.env.clone();
        }
        result
    }

    fn instruction(&mut self, instruction: &Instruction) -> Checked {
        self.instruction_in(instruction, InstructionContext::Effect, false)
    }

    /// Check an instruction whose start guard, if any, its decision or batch already evaluated.
    fn guarded_instruction(&mut self, instruction: &Instruction) -> Checked {
        self.instruction_in(instruction, InstructionContext::Effect, true)
    }

    fn record_counter_payment(&mut self, instruction: &Instruction, context: InstructionContext) {
        if context == InstructionContext::Cost
            && matches!(
                instruction.action,
                Action::Counter {
                    operation: CounterOperation::Remove {},
                    ..
                }
            )
        {
            self.env.paid_counters.insert(instruction.receipt);
        }
    }

    fn instruction_in(
        &mut self,
        instruction: &Instruction,
        context: InstructionContext,
        guard_checked: bool,
    ) -> Checked {
        self.check_advance_spell_instruction(instruction)?;
        if !self.instructions.insert(instruction.id) {
            return Err(self.error(WellFormedReason::DuplicateInstruction));
        }
        if instruction.context != context {
            return Err(self.error(if context == InstructionContext::Cost {
                WellFormedReason::ExpectedCost
            } else {
                WellFormedReason::CostOutsidePayment
            }));
        }
        self.at("actor", |checker| checker.player(&instruction.actor))?;
        self.at("source", |checker| {
            checker.ability_source(&instruction.source)
        })?;
        if let Some(precondition) = &instruction.precondition {
            self.at("precondition", |checker| {
                if precondition.protects != instruction.id {
                    return Err(checker.error(WellFormedReason::PreconditionTiming));
                }
                // Rechecking would also redefine the predicate's candidate bindings.
                if guard_checked {
                    return Ok(());
                }
                checker.boolean(&precondition.predicate)
            })?;
        }
        // Payment belongs to a K.pay transaction; an effect has no all-or-nothing rule for it.
        if context == InstructionContext::Effect
            && matches!(
                instruction.action,
                Action::Fusion { .. }
                    | Action::Resource {
                        operation: ResourceOperation::Pay,
                        ..
                    }
            )
        {
            return self.reject();
        }
        if matches!(instruction.action, Action::RevealUntil { .. })
            && (context != InstructionContext::Effect || instruction.precondition.is_some())
        {
            return self.reject();
        }
        let guarded_inputs = instruction
            .precondition
            .as_ref()
            .map(|_| (self.env.bindings.clone(), self.env.access.clone()));
        // The action publishes its output only after all of its inputs were checked.
        let previous_source = self.ability_source.replace(instruction.source.clone());
        let before_access = self.movement_input_access(&instruction.action);
        let result = self.at("action", |checker| {
            checker.action(&instruction.action, &instruction.actor)
        });
        self.ability_source = previous_source;
        result?;
        if super::perspective::performer(&instruction.action)
            .is_some_and(|performer| instruction.actor != *performer)
        {
            return self.reject();
        }
        let kind = if self.material_act_cost(instruction, context) {
            TypeId::of::<super::MaterialActOutcome>()
        } else {
            outcome(&instruction.action)
        };
        self.produce(instruction.receipt, kind)?;
        self.record_counter_payment(instruction, context);

        self.record_material_move(instruction, context);
        if let Action::Discard {
            mode: super::DiscardMode::Chosen { constraint },
            ..
        } = &instruction.action
            && constraint.cardinality
                == (Cardinality {
                    minimum: Nat(1),
                    maximum: Some(Nat(1)),
                })
            && instruction.precondition.is_none()
            && context == InstructionContext::Cost
        {
            self.env.single_discards.insert(instruction.receipt);
        }
        if let Some(access) = before_access {
            self.env
                .movement_before_access
                .insert(instruction.receipt, access);
        }
        self.observation(instruction);
        if let Some((bindings, access)) = guarded_inputs {
            // A skipped instruction has a receipt, but its output values were never produced.
            self.env.bindings = bindings;
            self.env.access = access;
        }
        Ok(())
    }

    fn ability_source(&mut self, source: &AbilitySource) -> Checked {
        if self
            .ability_source
            .as_ref()
            .is_some_and(|owner| owner != source)
        {
            return Err(self.error(WellFormedReason::InvalidEntry));
        }
        self.at("holder", |checker| checker.object(&source.holder))?;
        self.at("controller", |checker| checker.player(&source.controller))?;
        self.at("origin", |checker| checker.origin(&source.origin))
    }

    fn origin(&self, origin: &AbilityOrigin) -> Checked {
        match origin {
            AbilityOrigin::Printed { .. } => Ok(()),
            AbilityOrigin::Keyword { origin, .. } => self.origin(origin),
            AbilityOrigin::Granted { .. } => self.reject(),
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Action dispatch validates each supported shape before accepting it."
    )]
    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "Only explicitly supported shapes pass this gate."
    )]
    fn action(&mut self, action: &Action, instruction_actor: &PlayerRef) -> Checked {
        match action {
            Action::Delay { .. } => self.delay(action),
            Action::GameResult {
                players,
                result,
                source,
            } if *instruction_actor == (PlayerRef::Controller {})
                && super::victory::effect_players(players, *result)
                && self.ability_source.as_ref() == Some(source) =>
            {
                self.players(players)?;
                self.ability_source(source)
            }
            Action::ScheduleTurn {
                player: PlayerRef::Controller {},
                operation:
                    super::TurnOperation::InsertBefore {
                        anchor: super::ScheduleAnchor::NextTurn {},
                    }
                    | super::TurnOperation::SkipNext {},
                occurrence,
            } if *instruction_actor == (PlayerRef::Controller {}) => {
                self.define(*occurrence, BindingKind::Value)
            }
            Action::Shuffle { deck, scope, .. }
                if super::shuffle::action(action) && instruction_actor == deck =>
            {
                self.player(deck)?;
                if let super::ShuffleScope::Subset { cards } = scope {
                    self.selector(cards)?;
                    let Some(receipt) = super::shuffle::consumed(action) else {
                        return self.reject();
                    };
                    self.env.receipts.remove(&receipt);
                    self.env.receipt_access.remove(&receipt);
                    self.env.movement_before_access.remove(&receipt);
                }
                Ok(())
            }

            Action::PlayCard { .. } => {
                let Some(card) = super::nested_play::card_operand(action) else {
                    return self.reject();
                };
                self.object(card)
            }
            Action::PlayAbility {
                ability: AbilityOperand::Selected { selection },
                controller: PlayerRef::Controller {},
                cost_policy,
                trigger_policy: AbilityTriggerPolicy::IgnoreAsAuthorized,
            } => {
                if instruction_actor != &(PlayerRef::Controller {}) {
                    return self.reject();
                }
                let Some(slot) = self.env.bindings.get(&selection.key()) else {
                    return Err(self.error(WellFormedReason::UnavailableBinding));
                };
                let BindingKind::Ability(filter) = slot.kind else {
                    return Err(self.error(WellFormedReason::BindingType));
                };
                if !super::ability_play::compatible_cost(filter, *cost_policy) {
                    return Err(self.error(WellFormedReason::BindingType));
                }
                self.reference(*selection, BindingKind::Ability(filter))
            }
            Action::DriveCheck { player, source, .. } => {
                self.player(player)?;
                self.ability_source(source)
            }
            Action::Draw {
                player,
                count,
                mode,
            } => {
                self.stepwise(mode, player, super::StepwiseTiming::BeforeDraw)?;
                self.player(player)?;
                self.integer(count)
            }
            Action::Random {
                population,
                visibility,
                ..
            } => {
                self.selector(population)?;
                self.visibility(visibility)
            }
            Action::RedirectAttack { attacker, target } => {
                self.selector(&Selector::Bound {
                    reference: *attacker,
                })?;
                self.recipients(&RecipientSet::Bound {
                    recipients: *target,
                })
            }
            Action::RevealUntil {
                deck,
                candidate,
                predicate,
                ..
            } if super::reveal_until::cost_filter(action).is_some()
                && *instruction_actor == (PlayerRef::Controller {}) =>
            {
                self.isolated(|checker| {
                    checker.env.chooser = Some(deck.clone());
                    checker.env.private_choice = true;
                    checker.candidate(*candidate, predicate)
                })
            }
            Action::Look {
                viewer,
                zone,
                count,
                mode,
                ..
            } => {
                self.stepwise(mode, viewer, super::StepwiseTiming::AfterLook)?;
                self.player(viewer)?;
                self.player(&zone.player)?;
                self.natural(count)
            }
            Action::Counter {
                holder,
                operation,
                amount,
                ..
            } => {
                self.holder(holder)?;
                if let CounterOperation::Move { to } = operation {
                    self.holder(to)?;
                }
                self.natural(amount)
            }
            Action::FlipUp { objects, faces } if faces.is_empty() => self.selector(objects),
            Action::Destroy { objects }
            | Action::Banish { objects }
            | Action::Reveal { objects }
            | Action::CopyOriginal { objects }
            | Action::FlipDown { objects }
            | Action::Posture { objects, .. } => self.selector(objects),
            Action::SummonRevealed { ranked, .. } => self.receipt(ranked),
            Action::Transform {
                objects,
                into: super::TokenAllocation::Single { .. },
                entry_effects,
            } if entry_effects.is_empty() => self.selector(objects),
            // Each template once: the count read is the literal template count, never a dynamic total.
            Action::Transform {
                objects,
                into:
                    super::TokenAllocation::EachExactlyOnce {
                        templates,
                        total: Expr::Literal(Nat(total)),
                        actor: PlayerRef::Controller {},
                        decision,
                        ..
                    },
                entry_effects,
            } if entry_effects.is_empty()
                && templates.len() >= 2
                && u64::try_from(templates.len()).ok() == Some(*total)
                && templates.iter().enumerate().all(|(index, template)| {
                    !templates.iter().take(index).any(|other| other == template)
                })
                && self
                    .selection_maximum(objects)
                    .is_some_and(|maximum| maximum <= templates.len()) =>
            {
                if !self.decisions.insert(*decision) {
                    return Err(self.error(WellFormedReason::DuplicateDecision));
                }
                self.selector(objects)
            }
            Action::Dice {
                operation: DiceOperation::Roll {},
                result,
            } => self.define(*result, BindingKind::Value),
            Action::Declare { actor, declaration } => {
                if !self.env.choices {
                    return self.reject();
                }
                self.player(actor)?;
                self.declaration(declaration)
            }
            Action::Discard { player, mode } => self.discard(player, mode),
            Action::Fusion { .. } => self.fusion(action),
            Action::Grant {
                subjects,
                abilities,
                duration,
                provider,
            } => self.grant(subjects, abilities, duration, provider),
            Action::RemoveAbility {
                subjects, duration, ..
            } if super::ability_suppression::supported(action) => {
                self.installed_duration(duration)?;
                self.selector(subjects)
            }
            Action::Damage {
                recipients,
                amount,
                flags,
                source,
                batch,
            } => self.damage(recipients, amount, *flags, source, *batch),
            Action::BoxPilot {
                subject,
                mode: super::BoxPilotMode::Boxed { duration, cutoff },
            } => {
                if !matches!(subject, ObjectOperand::Selected { .. })
                    || duration.anchor != (super::TimeAnchor::Installation {})
                    || duration.usage.is_some()
                    || !duration.intervals.is_empty()
                    || !matches!(&duration.end, super::DurationEnd::NextTurnEnd {player} if *player == super::events::timing::opponent())
                    || *cutoff
                        != (super::TimestampBasis::ProperPlay {
                            execution: super::ExecutionRef::Current {},
                        })
                {
                    return self.reject();
                }
                self.object(subject)
            }
            Action::BoxPilot {
                subject,
                mode: super::BoxPilotMode::Pilot { duration },
            } => {
                if *subject != (ObjectOperand::SourceHolder {}) {
                    return self.reject();
                }
                self.object(subject)?;
                if duration.end != (super::DurationEnd::CurrentTurnEnd {})
                    || duration.anchor != (super::TimeAnchor::Installation {})
                    || duration.usage.is_some()
                    || !duration.intervals.is_empty()
                {
                    return self.reject();
                }
                Ok(())
            }
            Action::LimitBreak { holder, .. } => {
                if !matches!(holder, ObjectOperand::Selected { .. }) {
                    return self.reject();
                }
                self.object(holder)
            }
            Action::Equip {
                holder, template, ..
            } => {
                if template.0.is_empty() {
                    return self.reject();
                }
                self.object(holder)
            }
            Action::Token {
                tokens,
                destination,
                output,
                initial_state,
                entry_effects,
                ..
            } => {
                if !entry_effects.is_empty() {
                    return self.reject();
                }
                self.tokens(tokens, destination, initial_state.as_ref())?;
                self.define(*output, BindingKind::Value)
            }
            Action::Transfer {
                objects,
                destination_controller,
            } => {
                self.selector(objects)?;
                self.player(destination_controller)
            }
            Action::Life { player, change } => {
                self.player(player)?;
                match change {
                    super::NumericChange::SetOriginal {} => self.reject(),
                    super::NumericChange::Add { amount } | super::NumericChange::Set { amount } => {
                        self.integer(amount)
                    }
                }
            }
            Action::Resource { player, amount, .. } => {
                self.player(player)?;
                self.integer(amount)
            }
            Action::RideDrive {
                subject, operation, ..
            } => {
                self.object(subject)?;
                match operation {
                    super::RideDriveOperation::AttachDrivePoint { resource } => {
                        self.object(resource)
                    }
                    super::RideDriveOperation::GainDrive {} => Ok(()),
                }
            }
            Action::MealRace {
                subject,
                amount,
                resource_links,
                ..
            } => {
                self.object(subject)?;
                self.natural(amount)?;
                for object in resource_links {
                    self.object(object)?;
                }
                Ok(())
            }
            Action::Evolve {
                subject,
                form,
                mode,
                link,
            } if *mode == super::EvolutionMode::Normal
                && matches!(&form.object, ObjectOperand::Bound { binding }
                        if self.env.evolution_form == Some(*binding)) =>
            {
                self.object(subject)?;
                self.object(&form.object)?;
                self.define(*link, BindingKind::Value)
            }
            Action::Move {
                objects,
                movement,
                reason,
            } => {
                if self.env.discard_source.is_some()
                    && matches!(objects,
                    Selector::Objects { objects } if objects.contains(&ObjectOperand::SourceHolder {}))
                {
                    return self.reject();
                }
                if movement.order.is_none() {
                    if let Some(result) = self.discard_movement(objects, movement, *reason) {
                        result?;
                    } else {
                        self.selector(objects)?;
                    }
                }
                self.movement(movement, Some(*reason), objects, instruction_actor)
            }
            Action::Search {
                decision,
                player,
                deck,
                candidate,
                filter,
                cardinality,
                groups,
                destination,
                continuation,
            } => {
                if !self.decisions.insert(*decision) {
                    return Err(self.error(WellFormedReason::DuplicateDecision));
                }
                self.search(
                    player,
                    deck,
                    *candidate,
                    filter,
                    *cardinality,
                    groups.as_ref(),
                    destination.as_ref(),
                    *continuation,
                )
            }
            Action::InstallEffect {
                subjects,
                capture,
                effect,
                duration,
            } => {
                if super::player_rules::PlayerRule::from_effect(effect).is_some()
                    && *instruction_actor != (PlayerRef::Controller {})
                {
                    return self.reject();
                }
                self.install(subjects, *capture, effect, duration)
            }
            Action::Modify {
                subjects,
                patch,
                expires,
                source,
            } => self.modify(subjects, patch, expires, *source),
            Action::Order {
                decision,
                cards,
                destinations,
                chooser,
                visibility,
            } => {
                if chooser != instruction_actor {
                    return self.reject();
                }
                if !self.decisions.insert(*decision) {
                    return Err(self.error(WellFormedReason::DuplicateDecision));
                }
                self.order(cards, destinations, chooser, visibility)
            }
            _ => self.reject(),
        }
    }

    fn declaration(&mut self, declaration: &Declaration) -> Checked {
        match declaration {
            Declaration::NonnegativeInteger { binding } => {
                self.define(*binding, BindingKind::Value)
            }
            Declaration::BoundedInteger {
                minimum,
                maximum,
                binding,
            } => {
                if minimum.0 > maximum.0 {
                    return Err(self.error(WellFormedReason::InvalidCardinality));
                }
                self.define(*binding, BindingKind::Value)
            }
            Declaration::CardNames { binding, .. } => self.define(*binding, BindingKind::Value),
        }
    }

    fn stepwise(
        &mut self,
        mode: &StepwiseMode,
        actor: &PlayerRef,
        timing: super::StepwiseTiming,
    ) -> Checked {
        let StepwiseMode::UpToStepwise { decision } = mode else {
            return Ok(());
        };
        if !self.env.choices {
            return self.reject();
        }
        if !self.decisions.insert(decision.id) {
            return Err(self.error(WellFormedReason::DuplicateDecision));
        }
        if decision.actor != *actor || decision.timing != timing {
            return Err(self.error(WellFormedReason::DecisionTiming));
        }
        if !matches!(&decision.visibility, super::Visibility::Only { players }
            if players.relative_to == *actor && players.relation == PlayerRelation::SelfPlayer
                && players.cardinality.minimum == Nat(1) && players.cardinality.maximum == Some(Nat(1)))
        {
            return self.reject();
        }
        self.player(&decision.actor)
    }

    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "Only explicitly supported shapes pass this gate."
    )]
    fn capture(&mut self, capture: &Capture) -> Checked {
        match capture {
            Capture::Integer { at, value, into } => {
                let access = self.capture_access(*at, |checker| checker.integer(value));
                self.frozen(*at, |checker| checker.integer(value))?;
                self.define(into.binding, BindingKind::Capture)?;
                self.save_access(into.binding.key(), access);
                Ok(())
            }
            Capture::Natural { at, value, into } => {
                let access = self.capture_access(*at, |checker| checker.natural(value));
                self.frozen(*at, |checker| checker.natural(value))?;
                self.define(into.binding, BindingKind::Capture)?;
                self.save_access(into.binding.key(), access);
                Ok(())
            }
            Capture::Boolean { at, value, into } => {
                let access = self.capture_access(*at, |checker| checker.boolean(value));
                self.frozen(*at, |checker| checker.boolean(value))?;
                self.define(into.binding, BindingKind::Capture)?;
                self.save_access(into.binding.key(), access);
                Ok(())
            }
            Capture::Objects { at, value, into } => {
                self.env.capture_times.insert(into.binding.key(), *at);
                let access = self.capture_access(*at, |checker| checker.selector(value));
                self.frozen(*at, |checker| checker.selector(value))?;
                self.define(into.binding, BindingKind::Capture)?;
                self.save_access(into.binding.key(), access);
                Ok(())
            }
            Capture::Names {
                at: at @ CaptureTime::AtSelection { .. },
                value: Expr::Live(read),
                into,
            } if matches!(
                read.as_ref(),
                super::NamesRead::Names {
                    object: ObjectView::Selected { .. }
                }
            ) =>
            {
                let value = &Expr::Live(read.clone());
                let access = self.capture_access(*at, |checker| checker.names(value));
                self.frozen(*at, |checker| checker.names(value))?;
                self.define(into.binding, BindingKind::Capture)?;
                self.save_access(into.binding.key(), access);
                Ok(())
            }
            Capture::Name {
                at: at @ CaptureTime::AtSelection { .. },
                value: Expr::Compute(operation),
                into,
            } if matches!(
                operation.as_ref(),
                super::NameOperation::UniqueName {
                    object: ObjectView::Selected { .. }
                }
            ) =>
            {
                let value = &Expr::Compute(operation.clone());
                let access = self.capture_access(*at, |checker| checker.name(value));
                self.frozen(*at, |checker| checker.name(value))?;
                self.define(into.binding, BindingKind::Capture)?;
                self.save_access(into.binding.key(), access);
                Ok(())
            }
            Capture::Player { at, value, into } => {
                let access = self.capture_access(*at, |checker| checker.player_value(value));
                self.frozen(*at, |checker| checker.player_value(value))?;
                self.define(into.binding, BindingKind::Capture)?;
                self.save_access(into.binding.key(), access);
                Ok(())
            }
            _ => self.reject(),
        }
    }

    fn frozen(&mut self, at: CaptureTime, check: impl FnOnce(&mut Self) -> Checked) -> Checked {
        if let Some(expected) = self.capture_time {
            if at != expected {
                return Err(self.error(WellFormedReason::CaptureTiming));
            }
            return check(self);
        }
        match at {
            CaptureTime::AtResolution { scope } if scope != self.root => {
                Err(self.error(WellFormedReason::WrongScope))
            }
            // AtResolution freezes once on entering the execution. Only the root body's leading
            // captures run at that instant; a later node would observe the body's own changes.
            CaptureTime::AtResolution { .. } if !self.entry => self.reject(),
            // Leading captures freeze together, so none may depend on another.
            CaptureTime::AtResolution { .. } => {
                let current = self.env.clone();
                self.env = self.resolution_entry.clone();
                self.capture_time = Some(at);
                let result = check(self);
                self.capture_time = None;
                self.env = current;
                result
            }
            CaptureTime::AtPlay { .. }
            | CaptureTime::AtSelection { .. }
            | CaptureTime::AtEvent { .. } => Err(self.error(WellFormedReason::CaptureTiming)),
        }
    }
}

// Nonprojectable results still occupy unique receipt slots.
struct OpaqueOutcome;
const fn outcome(action: &Action) -> TypeId {
    match action {
        Action::Evolve { .. } => TypeId::of::<super::EvolutionOutcome>(),
        Action::Discard { .. } => TypeId::of::<super::DiscardOutcome>(),
        Action::Draw { .. } => TypeId::of::<CardQuantityOutcome>(),
        Action::Look { .. } => TypeId::of::<LookOutcome>(),
        Action::RevealUntil { .. } => TypeId::of::<super::RevealUntilOutcome>(),
        Action::Reveal { .. } => TypeId::of::<super::RevealOutcome>(),
        Action::Random { .. } => TypeId::of::<super::RandomOutcome>(),
        Action::Counter { .. } => TypeId::of::<CounterQuantityOutcome>(),
        Action::FlipDown { .. } | Action::FlipUp { .. } => TypeId::of::<FlipOutcome>(),
        Action::Damage { .. } => TypeId::of::<super::DamageQuantityOutcome>(),
        Action::Token { .. } => TypeId::of::<super::TokenOutcome>(),
        Action::Move { .. } | Action::SummonRevealed { .. } => TypeId::of::<super::MoveOutcome>(),
        Action::Destroy { .. } => TypeId::of::<super::DestroyOutcome>(),
        Action::Banish { .. } => TypeId::of::<super::BanishOutcome>(),
        Action::Transform { .. } => TypeId::of::<super::TransformOutcome>(),
        Action::Search { .. } => TypeId::of::<super::SearchOutcome>(),
        Action::Order { .. } => TypeId::of::<super::OrderOutcome>(),
        Action::Fusion { .. } => TypeId::of::<super::FusionOutcome>(),
        Action::InstallEffect { .. }
        | Action::Transfer { .. }
        | Action::Life { .. }
        | Action::Shuffle { .. }
        | Action::Posture { .. }
        | Action::Resource { .. }
        | Action::Modify { .. }
        | Action::Grant { .. }
        | Action::RemoveAbility { .. }
        | Action::Delay { .. }
        | Action::PlayCard { .. }
        | Action::PlayAbility { .. }
        | Action::MealRace { .. }
        | Action::RideDrive { .. }
        | Action::DriveCheck { .. }
        | Action::Equip { .. }
        | Action::LimitBreak { .. }
        | Action::Dice { .. }
        | Action::Declare { .. }
        | Action::ScheduleTurn { .. }
        | Action::GameResult { .. }
        | Action::RedirectAttack { .. }
        | Action::CopyOriginal { .. }
        | Action::BoxPilot { .. } => TypeId::of::<OpaqueOutcome>(),
    }
}
