use super::{
    AbilitySource, BodyContext, Located, LoweringError, Node, SourceSpan, ast, unsupported,
};
use crate::ir::{
    AbilityChoiceKind, AbilityCostPolicy, AbilityOperand, AbilityTriggerPolicy, Action, Binding,
    BoolRead, Cardinality, ChoiceDomain, Control, Decision, DecisionId, DecisionKind, Declinable,
    Expr, Instruction, InstructionContext, InstructionId, Nat, ObjectOperand, PlayerRef, Program,
    ReceiptId, Selector, Visibility,
};

impl BodyContext<'_> {
    pub(super) fn ability_play(
        &mut self,
        value: &ast::PlayAbility,
        path: &str,
        span: &SourceSpan,
        source: &AbilitySource,
    ) -> Result<Vec<Located<Node>>, LoweringError> {
        let (holder, filter, cost_policy) = match value {
            ast::PlayAbility::Trigger {
                of: ast::Objects::This(_),
                trigger: ast::AbilityPlayTrigger::EvolveTime,
                cost_policy: ast::AbilityPlayCost::Normal,
            } => (
                ObjectOperand::SourceHolder {},
                AbilityChoiceKind::EvolutionTime,
                AbilityCostPolicy::Normal,
            ),
            ast::PlayAbility::Ability {
                of: ast::Objects::Bound(name),
                ability: invocation,
                cost_policy: ast::AbilityPlayCost::WaiveOriginal,
            } if invocation.n == 1 && self.ability_holders.contains(name) => {
                let selection = *self.targets.get(name).ok_or_else(|| unsupported(path))?;
                (
                    ObjectOperand::Selected { selection },
                    AbilityChoiceKind::UnionBurst,
                    AbilityCostPolicy::WaiveOriginal,
                )
            }
            ast::PlayAbility::Trigger { .. } | ast::PlayAbility::Ability { .. } => {
                return Err(unsupported(path));
            }
        };
        self.ability_play_nodes(holder, filter, cost_policy, path, span, source)
    }

    fn ability_play_nodes(
        &mut self,
        holder: ObjectOperand,
        filter: AbilityChoiceKind,
        cost_policy: AbilityCostPolicy,
        path: &str,
        span: &SourceSpan,
        source: &AbilitySource,
    ) -> Result<Vec<Located<Node>>, LoweringError> {
        let binding = Binding::new(self.allocator.id(path)?, self.scope);
        let decision = Decision {
            id: DecisionId(self.card_allocator.id(path)?),
            captures: vec![],
            actor: PlayerRef::Controller {},
            domain: ChoiceDomain::Abilities {
                holder,
                filter,
                binding,
            },
            kind: DecisionKind::ResolutionChoice {
                may: Declinable::Required,
                cardinality: Cardinality {
                    minimum: Nat(1),
                    maximum: Some(Nat(1)),
                },
                precondition: None,
            },
            visibility: Visibility::Public {},
        };
        let id = self.card_allocator.id(path)?;
        let instruction = Instruction {
            id: InstructionId(id),
            receipt: ReceiptId(id),
            actor: PlayerRef::Controller {},
            source: source.clone(),
            precondition: None,
            context: InstructionContext::Effect,
            action: Action::PlayAbility {
                ability: AbilityOperand::Selected { selection: binding },
                controller: PlayerRef::Controller {},
                cost_policy,
                trigger_policy: AbilityTriggerPolicy::IgnoreAsAuthorized,
            },
        };
        Ok(vec![
            Self::located_step(span, path, Node::Decision { decision }),
            Self::located_step(
                span,
                path,
                Node::Instruction {
                    instruction: Box::new(instruction),
                },
            ),
        ])
    }
}

impl BodyContext<'_> {
    pub(super) fn copy_original(
        &mut self,
        name: &str,
        may_play: bool,
        path: &str,
        span: &SourceSpan,
        source: &AbilitySource,
    ) -> Result<Vec<Located<Node>>, LoweringError> {
        if !self.follower_targets.contains(name) {
            return Err(unsupported(path));
        }
        let reference = *self.targets.get(name).ok_or_else(|| unsupported(path))?;
        let id = self.card_allocator.id(path)?;
        let instruction = Instruction {
            id: InstructionId(id),
            receipt: ReceiptId(id),
            actor: PlayerRef::Controller {},
            source: source.clone(),
            precondition: None,
            context: InstructionContext::Effect,
            action: Action::CopyOriginal {
                objects: Selector::Bound { reference },
            },
        };
        let mut steps = vec![Self::located_step(
            span,
            path,
            Node::Instruction {
                instruction: Box::new(instruction),
            },
        )];
        if may_play {
            let follow_up = self.optional_copied_evolve(path, span, source)?;
            steps.push(Self::located_step(span, path, follow_up));
        }
        Ok(steps)
    }

    fn optional_copied_evolve(
        &mut self,
        path: &str,
        span: &SourceSpan,
        source: &AbilitySource,
    ) -> Result<Node, LoweringError> {
        let parent = self.scope;
        let scope = self.card_allocator.scope(path)?;
        let body_scope = self.card_allocator.scope(path)?;
        self.scope = body_scope;
        let body = self.ability_play_nodes(
            ObjectOperand::SourceHolder {},
            AbilityChoiceKind::CopiedEvolutionTime,
            AbilityCostPolicy::Normal,
            path,
            span,
            source,
        );
        self.scope = parent;
        let body = Program {
            scope: body_scope,
            steps: body?,
        };
        let bounds = Cardinality {
            minimum: Nat(0),
            maximum: Some(Nat(1)),
        };
        let id = self.card_allocator.id(path)?;
        let question = Node::Control {
            control: Control::May {
                body,
                receipt: ReceiptId(id),
                choice: Decision {
                    id: DecisionId(id),
                    captures: vec![],
                    actor: PlayerRef::Controller {},
                    domain: ChoiceDomain::Integer {
                        cardinality: bounds,
                        binding: Binding::new(self.allocator.id(path)?, body_scope),
                    },
                    kind: DecisionKind::ResolutionChoice {
                        may: Declinable::MayDecline,
                        cardinality: bounds,
                        precondition: None,
                    },
                    visibility: Visibility::Public {},
                },
            },
        };
        Ok(Node::Control {
            control: Control::If {
                condition: Expr::Live(Box::new(BoolRead::CopiedEvolutionTime {})),
                then_body: Program {
                    scope,
                    steps: vec![Self::located_step(span, path, question)],
                },
                else_body: None,
            },
        })
    }
}
