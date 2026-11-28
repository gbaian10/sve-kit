use super::{
    AbilitySource, Binding, BodyContext, Cardinality, Located, LoweringError, Nat, Node, PlayerRef,
    ReceiptId, SourceSpan, unsupported,
};
use crate::ir::{
    Action, ChoiceDomain, Decision, DecisionId, DecisionKind, Declinable, Instruction,
    InstructionContext, InstructionId, RecipientSet, Visibility,
};

impl BodyContext<'_> {
    pub(super) fn redirect_attack(
        &mut self,
        name: &str,
        path: &str,
        source: &SourceSpan,
        ability: &AbilitySource,
    ) -> Result<Vec<Located<Node>>, LoweringError> {
        if !self.follower_targets.contains(name) {
            return Err(unsupported(path));
        }
        let attacker = *self.targets.get(name).ok_or_else(|| unsupported(path))?;
        let target = Binding::new(self.allocator.id(path)?, self.scope);
        let bounds = Cardinality {
            minimum: Nat(0),
            maximum: Some(Nat(1)),
        };
        let mut span = source.clone();
        path.clone_into(&mut span.author_path);
        let decision = Located {
            source: span.clone(),
            node: Node::Decision {
                decision: Decision {
                    id: DecisionId(self.card_allocator.id(path)?),
                    captures: vec![],
                    actor: PlayerRef::Controller {},
                    domain: ChoiceDomain::Recipients {
                        candidates: RecipientSet::AttackRedirects { attacker },
                        cardinality: bounds,
                        binding: target,
                    },
                    kind: DecisionKind::ResolutionChoice {
                        may: Declinable::Required,
                        cardinality: bounds,
                        precondition: None,
                    },
                    visibility: Visibility::Public {},
                },
            },
        };
        let id = self.card_allocator.id(path)?;
        let redirect = Located {
            source: span,
            node: Node::Instruction {
                instruction: Box::new(Instruction {
                    id: InstructionId(id),
                    receipt: ReceiptId(id),
                    actor: PlayerRef::Controller {},
                    source: ability.clone(),
                    precondition: None,
                    context: InstructionContext::Effect,
                    action: Action::RedirectAttack { attacker, target },
                }),
            },
        };
        Ok(vec![decision, redirect])
    }
}
