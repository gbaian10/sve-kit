use super::super::{
    DecisionToken, DecisionView, DistributionMember, InputDomain, QuestionStage, TargetDomain, Wait,
};
use super::selection::{TargetCharacteristics, characteristics};
use super::{Execution, Game, Nat, Result, invalid, player_id, seat_name, unsupported};
use crate::game::internal::player::CandidateLinks;
use crate::game::player::QuestionPurpose;
use crate::game::player::SelectionQuestion;
use crate::game::player::Viewer;
use crate::ir::ObjectRef;
use crate::ir::Selector;
use crate::ir::{
    Binding, Cardinality, ChoiceDomain, DamageRecipient, Decision, DecisionId, PlayerId, PlayerRef,
    RecipientSet, RuntimeDamageRecipient,
};
use alloc::collections::BTreeSet;

#[derive(Clone, Debug)]
pub(in crate::game::internal) struct RecipientWait {
    links: CandidateLinks,
    formal_parameter: Option<DecisionId>,
    pub(in crate::game::internal) purpose: QuestionPurpose,
    pub(in crate::game::internal) binding: Binding<Vec<DamageRecipient>>,
    members: Vec<RuntimeDamageRecipient>,
    bounds: Cardinality,
    requirements: Vec<(ObjectRef, usize)>,
    required_score: usize,
    pub(in crate::game::internal) characteristics: Vec<(ObjectRef, TargetCharacteristics)>,
}

pub(super) fn check(candidates: &RecipientSet, bounds: Cardinality) -> Result<()> {
    if bounds.maximum.is_none() {
        return Err(unsupported("unbounded recipient targets"));
    }
    match candidates {
        RecipientSet::Leaders { players } if players.relative_to == (PlayerRef::Controller {}) => {
            Ok(())
        }
        RecipientSet::AttackRedirects { .. }
            if bounds
                == (Cardinality {
                    minimum: Nat(0),
                    maximum: Some(Nat(1)),
                }) =>
        {
            Ok(())
        }
        RecipientSet::Objects { objects } => super::selection::field_selector(objects),
        RecipientSet::Union { sets } if !sets.is_empty() => {
            for set in sets {
                check(set, bounds)?;
            }
            Ok(())
        }
        _ => Err(unsupported("recipient target candidates")),
    }
}

impl RecipientWait {
    pub(in crate::game::internal) fn play_declaration(
        &self,
        actor: PlayerId,
        members: &[RuntimeDamageRecipient],
    ) -> Option<super::super::PlayDeclaration> {
        self.formal_parameter
            .map(|decision| super::super::PlayDeclaration::Recipients {
                player: actor,
                decision,
                members: members.to_vec(),
            })
    }

    pub(in crate::game::internal) fn player_question(
        &self,
        game: &Game,
        actor: Viewer,
        domain: &TargetDomain,
    ) -> Result<SelectionQuestion> {
        let references = self
            .members
            .iter()
            .map(|member| {
                if let RuntimeDamageRecipient::Object { object } = member {
                    Some(*object)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        let mut question = game.player_selection(actor, domain, &references, &self.links)?;
        for (member, reference) in question.members.iter_mut().zip(&references) {
            if let Some(reference) = reference {
                member.rules_names = Some(
                    self.characteristics
                        .iter()
                        .find(|(candidate, _)| candidate == reference)
                        .ok_or_else(|| invalid("missing recipient rules names"))?
                        .1
                        .player_names(),
                );
            }
        }
        super::target_priority::expose(
            &mut question,
            &references,
            &self.requirements,
            self.required_score,
        )?;
        Ok(question)
    }

    pub(in crate::game::internal) fn validate(
        &self,
        handles: &[u64],
    ) -> Result<Vec<RuntimeDamageRecipient>> {
        if !super::super::contains(
            self.bounds,
            Nat(u64::try_from(handles.len()).map_err(invalid)?),
        ) {
            return Err(invalid("target cardinality"));
        }
        let mut unique = BTreeSet::new();
        let selected = handles
            .iter()
            .map(|handle| {
                if !unique.insert(*handle) {
                    return Err(invalid("duplicate target handle"));
                }
                self.members
                    .get(usize::try_from(*handle).map_err(invalid)?)
                    .copied()
                    .ok_or_else(|| invalid("foreign target handle"))
            })
            .collect::<Result<Vec<_>>>()?;
        if self.priority_score(&selected) != self.required_score {
            return Err(invalid("required target priority"));
        }
        Ok(selected)
    }

    fn priority_score(&self, members: &[RuntimeDamageRecipient]) -> usize {
        self.requirements
            .iter()
            .filter(|(object, _)| {
                members.contains(&RuntimeDamageRecipient::Object { object: *object })
            })
            .map(|(_, count)| *count)
            .sum()
    }

    pub(in crate::game::internal) fn selections(&self) -> Result<Vec<Vec<RuntimeDamageRecipient>>> {
        if self.members.len() > 12 {
            return Err(unsupported(
                "recipient target feasibility exceeds both fields and leaders",
            ));
        }
        let end = 1_u64
            .checked_shl(u32::try_from(self.members.len()).map_err(invalid)?)
            .ok_or_else(|| invalid("target plan overflow"))?;
        let mut selections = vec![];
        for mask in 0..end {
            let handles = (0..self.members.len())
                .filter(|index| mask & (1_u64 << index) != 0)
                .map(|index| u64::try_from(index).map_err(invalid))
                .collect::<Result<Vec<_>>>()?;
            if super::super::contains(
                self.bounds,
                Nat(u64::try_from(handles.len()).map_err(invalid)?),
            ) && let Ok(selected) = self.validate(&handles)
            {
                selections.push(selected);
            }
        }
        Ok(selections)
    }
}

impl Game {
    pub(in crate::game::internal) fn recipient_target_domain(
        &self,
        execution: &Execution,
        decision: &Decision,
    ) -> Result<(RecipientWait, TargetDomain)> {
        let ChoiceDomain::Recipients {
            candidates,
            cardinality,
            binding,
        } = &decision.domain
        else {
            return Err(unsupported("recipient target domain"));
        };
        check(candidates, *cardinality)?;
        let mut members = vec![];
        self.recipient_candidates(execution, candidates, &mut members)?;
        let objects = members
            .iter()
            .filter_map(|member| match member {
                RuntimeDamageRecipient::Object { object } => Some(*object),
                RuntimeDamageRecipient::Leader { .. } => None,
            })
            .collect::<Vec<_>>();
        let requirements = if matches!(candidates, RecipientSet::AttackRedirects { .. }) {
            vec![]
        } else {
            self.target_requirements(
                execution,
                execution.player(self, &decision.actor)?,
                &objects,
            )?
        };
        let mut scores = requirements
            .iter()
            .map(|(_, count)| *count)
            .collect::<Vec<_>>();
        scores.sort_unstable_by(|left, right| right.cmp(left));
        let maximum = cardinality.maximum.map_or(members.len(), |n| {
            usize::try_from(n.0).unwrap_or(usize::MAX)
        });
        let required_score = scores.into_iter().take(maximum).sum();
        let saved = objects
            .iter()
            .map(|&object| Ok((object, characteristics(self, execution.object_id(object)?)?)))
            .collect::<Result<Vec<_>>>()?;
        let public = members
            .iter()
            .enumerate()
            .map(|(index, member)| {
                let (player, card, name) = match member {
                    RuntimeDamageRecipient::Leader { player } => (*player, None, None),
                    RuntimeDamageRecipient::Object { object } => {
                        let id = execution.object_id(*object)?;
                        let current = self.object(id)?;
                        if current.generation != object.generation.0 || current.zone != "field" {
                            return Err(unsupported("stale recipient target"));
                        }
                        (
                            player_id(&current.controller)?,
                            Some(current.card.clone()),
                            Some(self.card_name(id)?),
                        )
                    }
                };
                Ok(DistributionMember {
                    handle: u64::try_from(index).map_err(invalid)?,
                    player,
                    card,
                    name,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok((
            RecipientWait {
                links: CandidateLinks::capture(
                    self,
                    execution,
                    members.iter().filter_map(|member| {
                        if let RuntimeDamageRecipient::Object { object } = member {
                            Some(*object)
                        } else {
                            None
                        }
                    }),
                )?,
                formal_parameter: None,
                purpose: super::super::player::purpose(&decision.kind),
                binding: *binding,
                members,
                bounds: *cardinality,
                requirements,
                required_score,
                characteristics: saved,
            },
            TargetDomain {
                members: public,
                cardinality: *cardinality,
                distinct_names: false,
                original_costs: None,
                roles: vec![],
            },
        ))
    }

    fn recipient_candidates(
        &self,
        execution: &Execution,
        candidates: &RecipientSet,
        members: &mut Vec<RuntimeDamageRecipient>,
    ) -> Result<()> {
        match candidates {
            RecipientSet::AttackRedirects { attacker } => {
                self.attack_redirect_candidates(execution, *attacker, members)?;
            }
            RecipientSet::Leaders { .. } => {
                for member in execution.recipients(self, candidates)?.members() {
                    if !members.contains(member) {
                        members.push(*member);
                    }
                }
            }
            RecipientSet::Objects { objects } => {
                for object in execution.public_field_objects(self, objects)? {
                    let id = execution.object_id(object)?;
                    if self.targetable_by(id, seat_name(execution.context.controller)?)? {
                        if self.restricted(id, "choose")? {
                            return Err(unsupported("target permission"));
                        }
                        let member = RuntimeDamageRecipient::Object { object };
                        if !members.contains(&member) {
                            members.push(member);
                        }
                    }
                }
            }
            RecipientSet::Union { sets } => {
                for set in sets {
                    self.recipient_candidates(execution, set, members)?;
                }
            }
            _ => return Err(unsupported("recipient target candidates")),
        }
        Ok(())
    }

    pub(in crate::game::internal) fn internal_resolution_recipient(
        &mut self,
        execution: &mut Execution,
        decision: &Decision,
    ) -> Result<()> {
        super::selection::check_resolution(decision)?;
        let (mut wait, mut domain) = self.recipient_target_domain(execution, decision)?;
        let available = u64::try_from(wait.members.len()).map_err(invalid)?;
        // Resolving choices do as much as possible, while formal play stays strict.
        wait.bounds.minimum = Nat(wait.bounds.minimum.0.min(available));
        domain.cardinality = wait.bounds;
        let actor = execution.context.controller;
        self.internal_wait(
            execution,
            decision.id,
            actor,
            InputDomain::Targets(domain),
            Wait::RecipientTargets(wait),
        )?;
        execution.question_stage = Some(QuestionStage::Resolve);
        Ok(())
    }

    pub(in crate::game::internal) fn internal_recipient_target(
        &self,
        execution: &mut Execution,
        decision: &Decision,
    ) -> Result<()> {
        let (mut wait, domain) = self.recipient_target_domain(execution, decision)?;
        wait.formal_parameter = Some(decision.id);
        if wait.bounds.minimum.0 > u64::try_from(wait.members.len()).map_err(invalid)? {
            return Err(crate::EngineFailure::IllegalPlay(
                "no legal play targets".into(),
            ));
        }
        execution.waiting = Some((
            DecisionView {
                token: DecisionToken {
                    execution: execution.id,
                    decision: decision.id,
                    epoch: 0,
                },
                actor: execution.context.controller,
                domain: InputDomain::Targets(domain),
            },
            Wait::RecipientTargets(wait),
        ));
        // This direct formal wait always replaces its stage; no branch may keep the prior one.
        execution.question_stage = Some(QuestionStage::Target);
        Ok(())
    }
}

impl Game {
    fn attack_redirect_candidates(
        &self,
        execution: &Execution,
        attacker: Binding<Selector>,
        members: &mut Vec<RuntimeDamageRecipient>,
    ) -> Result<()> {
        let defender = execution.context.controller;
        let Some(attacking_id) = self.live_redirect_attacker(execution, attacker)? else {
            return Ok(());
        };
        let opposing = self.object(attacking_id)?.controller.as_str();
        let attacking_seat = player_id(opposing)?;
        if attacking_seat == defender {
            return Err(invalid("redirect attacker controller"));
        }
        members.push(RuntimeDamageRecipient::Leader {
            player: attacking_seat,
        });
        for id in self.field_ids() {
            if id != attacking_id && self.object_type(&id)?.contains("フォロワー") {
                members.push(RuntimeDamageRecipient::Object {
                    object: execution.reference(self, &id)?,
                });
            }
        }
        Ok(())
    }

    fn live_redirect_attacker<'game>(
        &'game self,
        execution: &Execution,
        attacker: Binding<Selector>,
    ) -> Result<Option<&'game str>> {
        let current = self.attacker_against_leader(seat_name(execution.context.controller)?)?;
        let Some(current) = current else {
            return Ok(None);
        };
        let selected = execution.objects(
            self,
            &Selector::Bound {
                reference: attacker,
            },
        )?;
        let [selected] = selected.as_slice() else {
            return Ok(None);
        };
        Ok((execution.object_id(*selected)? == current
            && self.object(current)?.generation == selected.generation.0)
            .then_some(current))
    }

    pub(in crate::game::internal) fn internal_attack_redirect(
        &mut self,
        execution: &Execution,
        attacker: Binding<Selector>,
        target: Binding<Vec<DamageRecipient>>,
    ) -> Result<()> {
        let Some(current) = self
            .live_redirect_attacker(execution, attacker)?
            .map(str::to_owned)
        else {
            return Ok(());
        };
        let recipients = execution.recipients(self, &RecipientSet::Bound { recipients: target })?;
        let [recipient] = recipients.members() else {
            return Ok(());
        };
        let (target_id, generation) = match recipient {
            RuntimeDamageRecipient::Leader { player } => {
                (format!("{}.leader", seat_name(*player)?), None)
            }
            RuntimeDamageRecipient::Object { object } => (
                execution.object_id(*object)?.to_owned(),
                Some(object.generation.0),
            ),
        };
        self.retarget_leader_attack(
            seat_name(execution.context.controller)?,
            &current,
            &target_id,
            generation,
        )
    }
}
