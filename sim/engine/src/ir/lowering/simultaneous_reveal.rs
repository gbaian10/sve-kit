use super::{
    AbilitySource, Binding, BodyContext, Cardinality, Expr, Located, LoweringError, Nat, Node,
    PlayerRef, PlayerRelation, PlayerSet, ReceiptId, SelectionView, Selector, SourceSpan,
    TextQuantifier, ZoneKind, ast, unsupported,
};
use crate::ir::{
    Action, Bool, CardKind, ChoiceDomain, Decision, DecisionId, DecisionKind, Declinable,
    Disjointness, Instruction, InstructionContext, InstructionId, ObjectReceipt, ObjectRef,
    PositiveNat, Predicate, ReceiptLocation, ReceiptReference, SelectionConstraint, SelectionGroup,
    Visibility, events::timing::opponent_of,
};

const fn seat(actor: PlayerRef) -> PlayerSet {
    PlayerSet {
        relation: PlayerRelation::SelfPlayer,
        relative_to: actor,
        cardinality: Cardinality {
            minimum: Nat(1),
            maximum: Some(Nat(1)),
        },
        text_quantifier: TextQuantifier::Implicit,
    }
}

fn non_spell(candidate: Binding<ObjectRef>) -> Expr<Bool> {
    let spell = super::selection::field_filter(
        &super::selection::ObjectFilter {
            kind: Some(CardKind::Spell),
            ..super::selection::ObjectFilter::default()
        },
        candidate,
    );
    Expr::Compute(Box::new(Predicate::Not { predicate: spell }))
}

impl BodyContext<'_> {
    pub(super) fn reveal_hand_picks(
        &mut self,
        reveal: &ast::Reveal,
        path: &str,
        source: &SourceSpan,
        ability: &AbilitySource,
    ) -> Result<Vec<Located<Node>>, LoweringError> {
        if !matches!(reveal.each_hand, Some(ast::HandRevealFilter::NonSpell))
            || reveal.r#ref.is_some()
            || reveal.top.is_some()
            || reveal.random.is_some()
            || self.local.observations.contains_key(&reveal.bind)
            || self.local.targets.contains_key(&reveal.bind)
            || self.local.searches.contains(&reveal.bind)
        {
            return Err(unsupported(path));
        }
        let mut source = source.clone();
        path.clone_into(&mut source.author_path);
        let mut steps = Vec::new();
        let mut picks = Vec::new();
        let bounds = Cardinality {
            minimum: Nat(0),
            maximum: Some(Nat(1)),
        };
        for actor in [PlayerRef::Active {}, opponent_of(PlayerRef::Active {})] {
            let selected = Binding::new(self.allocator.id(path)?, self.scope);
            let candidate = Binding::new(
                self.card_allocator.id(path)?,
                self.card_allocator.scope(path)?,
            );
            let predicate = non_spell(candidate);
            let chooser = seat(actor.clone());
            let domain = ChoiceDomain::Objects {
                binding: selected,
                target_roles: None,
                constraint: SelectionConstraint {
                    groups: vec![SelectionGroup {
                        selector: Selector::Zone {
                            players: chooser.clone(),
                            zone: ZoneKind::Hand,
                            view: SelectionView::Current {},
                            binding: candidate,
                            predicate: Box::new(predicate),
                        },
                        cardinality: bounds,
                    }],
                    cardinality: bounds,
                    distinct_by: None,
                    disjoint: Disjointness::Disjoint,
                    aggregate_bounds: vec![],
                },
            };
            steps.push(Located {
                source: source.clone(),
                node: Node::Decision {
                    decision: Decision {
                        id: DecisionId(self.card_allocator.id(path)?),
                        captures: vec![],
                        actor,
                        domain,
                        kind: DecisionKind::ResolutionChoice {
                            may: Declinable::Required,
                            cardinality: bounds,
                            precondition: None,
                        },
                        visibility: Visibility::Only { players: chooser },
                    },
                },
            });
            picks.push(Selector::Bound {
                reference: selected,
            });
        }

        let id = self.card_allocator.id(path)?;
        let receipt = ReceiptId(id);
        self.receipt_reads.hand_picks.insert(receipt);
        self.local.observations.insert(
            reveal.bind.clone(),
            ObjectReceipt::Reveal {
                receipt: ReceiptReference::new(receipt),
            },
        );
        steps.push(Located {
            source,
            node: Node::Instruction {
                instruction: Box::new(Instruction {
                    id: InstructionId(id),
                    receipt,
                    actor: PlayerRef::Controller {},
                    source: ability.clone(),
                    precondition: None,
                    context: InstructionContext::Effect,
                    action: Action::Reveal {
                        objects: Selector::Union { sets: picks },
                    },
                }),
            },
        });
        Ok(steps)
    }

    pub(super) fn summon_revealed(
        &self,
        summon: &ast::SummonRevealed,
        path: &str,
    ) -> Result<Action, LoweringError> {
        let Some(ObjectReceipt::Reveal { receipt }) = self.local.observations.get(&summon.from)
        else {
            return Err(unsupported(path));
        };
        if !matches!(receipt.location(), ReceiptLocation::Local { id }
            if self.receipt_reads.hand_picks.contains(id))
        {
            return Err(unsupported(path));
        }
        Ok(Action::SummonRevealed {
            ranked: receipt.clone(),
            cost_rank: PositiveNat(summon.cost_rank),
        })
    }
}
