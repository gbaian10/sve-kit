use super::super::grant::EffectiveAbility;
use super::super::{Execution, admission, grant};
use super::{Ability, Game, Located, Result, invalid, unsupported};
use crate::EngineFailure;
use crate::game::internal::memo::{StaticGrants, memoized};
use crate::game::memo::Shared;
use crate::game::object_table::{Locate, ObjectSlot};
use crate::game::{Object, Seat, object_state::Flag};
use crate::ir::static_declarations::{self, Family};
use crate::ir::{
    AbilityKind, AbilityOrigin, AbilityQualification, Action, Bool, CharacteristicPatch,
    ContinuousLayer, Control, Duration, DurationEnd, Effect, EffectTarget, Expr, FaceId,
    GrantedAbility, Instruction, InstructionContext, InstructionId, KeywordId, Node, ObjectOperand,
    ObjectRef, ObjectRelation, ObjectView, PlayerRef, Program, ReceiptId, Requirements, Selector,
    TextProvider, TimeAnchor, TimestampBasis, ZoneKind,
};
use alloc::collections::BTreeSet;
use alloc::sync::Arc;

pub(super) fn is_static(ability: &Ability) -> bool {
    ability.kind == AbilityKind::Static
        && matches!(ability.source.origin, AbilityOrigin::Printed { .. })
        && !ability.declarations.is_empty()
        && ability.declarations.iter().all(|effect| {
            matches!(
                effect,
                Effect::Continuous {
                    layer: ContinuousLayer::Ability,
                    patch: CharacteristicPatch::GrantAbility { .. },
                    ..
                }
            )
        })
}

fn grant_subjects(
    ability: &Ability,
    selector: &Selector,
    condition: Option<&Expr<Bool>>,
) -> Result<Selector> {
    Ok(if ability.active_zones == [ZoneKind::Equipment] {
        if condition.is_some()
            || !matches!(selector, Selector::Relation {
                object: ObjectView::Current { object }, relation: ObjectRelation::Equipment
            } if object.as_ref() == &ObjectOperand::SourceHolder {})
        {
            return Err(unsupported("equipment grants to its associated follower"));
        }
        // The scoped host relation reads only the public field endpoint.
        Selector::Objects {
            objects: vec![ObjectOperand::SourceHolder {}],
        }
    } else {
        selector.clone()
    })
}

fn check_header(ability: &Ability) -> Result<()> {
    if ability.kind != AbilityKind::Static
        || !matches!(ability.source.origin, AbilityOrigin::Printed { .. })
        || !matches!(
            ability.active_zones.as_slice(),
            [ZoneKind::Field | ZoneKind::Equipment] | [ZoneKind::Field, ZoneKind::Ex]
        )
        || ability.qualification != AbilityQualification::Ordinary
        || ability.source.holder != (ObjectOperand::SourceHolder {})
        || ability.source.controller != (PlayerRef::Controller {})
        || ability.play.is_some()
        || ability.trigger.is_some()
        || ability.body.is_some()
        || !ability.event_captures.is_empty()
        || ability.declarations.is_empty()
    {
        return Err(unsupported("static keyword header"));
    }
    Ok(())
}

pub(super) fn check(located: &Located<Ability>, declarations: &[Effect]) -> Result<()> {
    let ability = &located.node;
    check_header(ability)?;
    for effect in declarations {
        let Effect::Continuous {
            source,
            target: EffectTarget::Dynamic { selector },
            condition,
            patch: CharacteristicPatch::GrantAbility { abilities },
            layer: ContinuousLayer::Ability,
            timestamp,
            active_zones,
            duration,
            ..
        } = effect
        else {
            return Err(unsupported("static keyword declaration"));
        };
        if (ability.active_zones == [ZoneKind::Field, ZoneKind::Ex]
            && (condition.is_some()
                || !matches!(
                    abilities.as_slice(),
                    [GrantedAbility::Keyword {
                        keyword: KeywordId::Rush
                    }]
                )))
            || source != &ability.source
            || active_zones != &ability.active_zones
            || timestamp
                != &(TimestampBasis::ZoneEntry {
                    object: ObjectOperand::SourceHolder {},
                })
            || duration
                != &(Duration {
                    end: DurationEnd::NoTemporalExpiry {},
                    anchor: TimeAnchor::Installation {},
                    usage: None,
                    intervals: vec![],
                })
        {
            return Err(unsupported("static keyword lifetime"));
        }
        let subjects = grant_subjects(ability, selector, condition.as_ref())?;
        let program = declaration_program(
            located,
            subjects,
            condition.as_ref(),
            abilities.clone(),
            duration.clone(),
        );
        let requirements = Requirements::derive_program(&Located {
            node: program.clone(),
            source: located.source.clone(),
        });
        if requirements
            .required
            .iter()
            .any(|item| item.capability.code == "read.abilities")
        {
            return Err(unsupported("recursive static keyword dependency"));
        }
        // Reuse executable selector/value admission, without installing a frozen grant.
        admission::check_card(&program, &located.source, &ability.source, None)?;
    }
    Ok(())
}

fn declaration_program(
    located: &Located<Ability>,
    subjects: Selector,
    condition: Option<&Expr<Bool>>,
    abilities: Vec<GrantedAbility>,
    duration: Duration,
) -> Program {
    let body = Program {
        scope: located.node.scope,
        steps: vec![Located {
            source: located.source.clone(),
            node: Node::Instruction {
                instruction: Box::new(Instruction {
                    id: InstructionId(1),
                    actor: PlayerRef::Controller {},
                    source: located.node.source.clone(),
                    precondition: None,
                    context: InstructionContext::Effect,
                    receipt: ReceiptId(1),
                    action: Action::Grant {
                        subjects,
                        abilities,
                        duration,
                        provider: TextProvider {
                            provider: ObjectView::Current {
                                object: Box::new(ObjectOperand::SourceHolder {}),
                            },
                            face: FaceId(located.source.face.clone()),
                            ability: located.node.id,
                        },
                    },
                }),
            },
        }],
    };
    Program {
        scope: located.node.scope,
        steps: vec![Located {
            source: located.source.clone(),
            node: Node::Control {
                control: Control::If {
                    condition: scoped_condition(condition),
                    then_body: body,
                    else_body: None,
                },
            },
        }],
    }
}

/// Only live declaration inputs can observe the intermediate PP payment.
pub(in crate::game::internal) fn payment_dependent(located: &Located<Ability>) -> bool {
    located.node.declarations.iter().any(|effect| {
        let Effect::Continuous {
            target,
            condition,
            duration,
            ..
        } = effect
        else {
            return false;
        };
        let subjects = match target {
            EffectTarget::Dynamic { selector } => selector.clone(),
            EffectTarget::Captured { .. } => Selector::Objects { objects: vec![] },
        };
        // Granted bodies run after payment; inspect only the live condition and target.
        let program = declaration_program(
            located,
            subjects,
            condition.as_ref(),
            vec![],
            duration.clone(),
        );
        Requirements::derive_program(&Located {
            source: located.source.clone(),
            node: program,
        })
        .required
        .iter()
        .any(|item| item.capability.code == "internal.PlayerResource.PpCurrent")
    })
}

impl Game {
    pub(in crate::game::internal) fn admitted_front_without_local_definitions(
        &self,
        holder: impl Locate,
        object: &Object,
    ) -> Option<&admission::AdmittedCard> {
        if !object.uses_unmodified_front_face()
            || Seat::parse(&object.controller).is_none()
            || self.internal_has_local_definitions(holder)
        {
            return None;
        }
        self.card_runtime
            .definitions
            .admitted_card(self.object_printing_slot(object)?)
    }

    fn static_grant_providers(&self) -> impl Iterator<Item = Result<ObjectSlot>> {
        self.field_slots()
            .chain(self.state.objects.ex_and_equipment())
    }

    pub(super) fn may_have_static_grant_providers(&self) -> bool {
        // Use the same proof as the live provider scan, including sources that need validation.
        self.static_grant_providers().any(|source| {
            source
                .ok()
                .and_then(|slot| {
                    let object = self.object(slot).ok()?;
                    self.admitted_front_without_local_definitions(slot, object)
                })
                .is_none_or(admission::AdmittedCard::front_has_static_grant)
        })
    }

    pub(super) fn internal_static_keywords(&self, holder: impl Locate) -> Result<BTreeSet<String>> {
        self.internal_static_keyword_grants(holder)?
            .into_iter()
            .map(|(keyword, _)| {
                grant::keyword(keyword)
                    .map(str::to_owned)
                    .ok_or_else(|| unsupported("static keyword"))
            })
            .collect()
    }

    pub(in crate::game::internal) fn internal_static_keyword_grants(
        &self,
        holder: impl Locate,
    ) -> Result<Vec<(KeywordId, grant::GrantOrigin)>> {
        Ok(self
            .internal_static_grants(holder)?
            .iter()
            .filter_map(|(ability, origin)| match ability {
                GrantedAbility::Keyword { keyword } => Some((*keyword, origin.clone())),
                GrantedAbility::Definition { .. } => None,
            })
            .collect())
    }

    pub(in crate::game::internal) fn internal_static_grants(
        &self,
        holder: impl Locate,
    ) -> StaticGrants {
        let holder = self.locate(holder)?;
        memoized(
            self.content(),
            holder,
            |facts| &mut facts.grants,
            || {
                Ok(Shared::new(
                    self.internal_unfiltered_static_grants(holder)?
                        .iter()
                        .filter(|(_, origin)| !self.internal_suppresses_grant(holder, origin))
                        .cloned()
                        .collect(),
                ))
            },
        )
    }

    pub(in crate::game::internal) fn internal_unfiltered_static_grants(
        &self,
        holder: impl Locate,
    ) -> StaticGrants {
        let holder = self.locate(holder)?;
        memoized(
            self.content(),
            holder,
            |facts| &mut facts.unfiltered_grants,
            || self.unfiltered_static_grants(holder).map(Shared::new),
        )
    }

    fn unfiltered_static_grants(
        &self,
        holder: ObjectSlot,
    ) -> Result<Vec<(GrantedAbility, grant::GrantOrigin)>> {
        let recipient = self.object(holder)?;
        let mut keywords = Vec::new();
        if recipient.zone != "field" {
            return Ok(keywords);
        }
        let mut member = None;
        for provider in self.static_grant_providers() {
            let provider = provider?;
            if self.object(provider)?.zone == "equipment" && recipient.state.is(Flag::Silenced) {
                continue;
            }
            let Some(grants) = self.provider_grants(provider)? else {
                continue;
            };
            // Every provider's execution numbers objects in table order, so the recipient's
            // reference is the same for all of them.
            let member = match member {
                Some(member) => member,
                None => *member.insert(grants.execution.reference(self, holder)?),
            };
            for step in &grants.steps {
                let (ability, effect, members) = match step {
                    GrantStep::Failed(failure) => return Err(failure.clone()),
                    GrantStep::Reach {
                        ability,
                        effect,
                        members,
                    } => (ability, effect, members),
                };
                if !members
                    .as_ref()
                    .is_some_and(|members| members.contains(&member))
                {
                    continue;
                }
                let located = grants
                    .local
                    .get(*ability)
                    .ok_or_else(|| invalid("missing static grant ability"))?;
                let Some(Effect::Continuous {
                    patch: CharacteristicPatch::GrantAbility { abilities },
                    id,
                    ..
                }) = located.node.declarations.get(*effect)
                else {
                    return Err(invalid("missing static grant declaration"));
                };
                for granted in abilities {
                    keywords.push((
                        granted.clone(),
                        self.internal_static_origin(self.slot_id(provider)?, located, id.0)?,
                    ));
                }
            }
        }
        Ok(keywords)
    }

    /// A provider's static grant declarations and what each reaches now; `None` when it has
    /// none. Only the provider and the game are read, so every recipient shares one evaluation
    /// per content.
    fn provider_grants(&self, provider: ObjectSlot) -> Result<Option<Arc<ProviderGrants>>> {
        memoized(
            self.content(),
            provider,
            |facts| &mut facts.provider_grants,
            || {
                let object = self.object(provider)?;
                let zone = match object.zone.as_str() {
                    "equipment" => ZoneKind::Equipment,
                    "ex" => ZoneKind::Ex,
                    _ => ZoneKind::Field,
                };
                // An admitted front face cannot acquire a printed grant during play.
                // Copied faces, evolution and installed definitions need the live checks below.
                if self
                    .admitted_front_without_local_definitions(provider, object)
                    .is_some_and(|program| !program.front_has_static_grant())
                {
                    return Ok(None);
                }
                if !self.effective_printing_loaded(provider)?
                    && !self.internal_has_local_definitions(provider)
                {
                    return Ok(None);
                }
                let local = self.internal_local_abilities(provider)?;
                let static_abilities = local
                    .iter()
                    .enumerate()
                    .filter(|(_, located)| {
                        static_declarations::contains(&located.node, Family::Grant)
                            && located.node.active_zones.contains(&zone)
                    })
                    .collect::<Vec<_>>();
                if static_abilities.is_empty() {
                    return Ok(None);
                }
                let execution = self.provider_execution(provider, None)?;
                let mut steps = Vec::new();
                'abilities: for (ability, located) in static_abilities {
                    for (effect, declaration) in located.node.declarations.iter().enumerate() {
                        let Effect::Continuous {
                            target: EffectTarget::Dynamic { selector },
                            condition,
                            patch: CharacteristicPatch::GrantAbility { .. },
                            ..
                        } = declaration
                        else {
                            if static_declarations::family(declaration)
                                .is_some_and(|family| family != Family::Grant)
                            {
                                continue;
                            }
                            steps.push(GrantStep::Failed(unsupported("static keyword effect")));
                            break 'abilities;
                        };
                        let members = condition
                            .as_ref()
                            .map(|value| execution.boolean(self, value))
                            .transpose()
                            .and_then(|active| {
                                if active.is_some_and(|value| !value.0) {
                                    return Ok(None);
                                }
                                execution.objects(self, selector).map(Some)
                            });
                        match members {
                            Ok(members) => steps.push(GrantStep::Reach {
                                ability,
                                effect,
                                members,
                            }),
                            Err(failure) => {
                                steps.push(GrantStep::Failed(failure));
                                break 'abilities;
                            }
                        }
                    }
                }
                Ok(Some(Arc::new(ProviderGrants {
                    local,
                    execution,
                    steps,
                })))
            },
        )
    }
}

/// A provider's static grant declarations, in the order recipients read them.
pub(in crate::game::internal) struct ProviderGrants {
    local: Shared<EffectiveAbility>,
    execution: Execution,
    steps: Vec<GrantStep>,
}

impl PartialEq for ProviderGrants {
    // `Execution` has no equality. Recipients read only its object numbering, which comes from
    // the same object table that `local` and the members in `steps` were read from.
    fn eq(&self, other: &Self) -> bool {
        self.local == other.local && self.steps == other.steps
    }
}

#[derive(PartialEq)]
enum GrantStep {
    /// Indices into the provider's local abilities and that ability's declarations; the objects
    /// reached, `None` while the condition is false.
    Reach {
        ability: usize,
        effect: usize,
        members: Option<Vec<ObjectRef>>,
    },
    /// Evaluation stopped here; later declarations were never read.
    Failed(EngineFailure),
}

fn scoped_condition(condition: Option<&Expr<Bool>>) -> Expr<Bool> {
    condition.map_or(
        Expr::Literal(Bool(true)),
        super::super::source::mask_holder_posture,
    )
}
