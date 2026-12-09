//! Grants retain the text provider and receiving physical generation.

use super::duration::{EffectEnd, TurnInterval};
use super::{Execution, Game, InstructionOutcome, Result, invalid, unsupported};
use crate::game::Object;
use crate::game::internal::memo::memoized;
use crate::game::memo::Shared;
use crate::game::object_table::{Locate, ObjectSlot};
use crate::game::player::Viewer;
use crate::game::player::observation::{EffectSource, InstalledChange, InstalledEffect};
use crate::ir::events::subject::{SubjectFields, SubjectFilter};
use crate::ir::player_rules::controller_next_turn_start;
use crate::ir::{
    Ability, AbilityId, AbilityInstanceId, AbilityKind, AbilityOrigin, AbilityQualification,
    Action, CharacteristicPatch, Duration, DurationEnd, Effect, EffectId, EffectReference,
    EventPattern, GrantedAbility, Instruction, InstructionId, Interval, KeywordId, Located,
    ObjectOperand, ObjectRef, ObjectView, PlayerRef, RuntimeAbilitySource, ScopeId, Selector,
    SourceSpan, TimeAnchor, TriggerCondition, ZoneKind, granted_cost,
};
use crate::ir::{RideDriveOperation, TextProvider, UsageReference};
use alloc::borrow::Cow;
use alloc::collections::BTreeSet;
use alloc::sync::Arc;
use core::ops::Deref;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(in crate::game) struct KeywordState {
    generation: u64,
    grants: Vec<KeywordGrant>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct KeywordGrant {
    origin_record: super::observation::EffectOrigin,
    end: EffectEnd,
    interval: Option<TurnInterval>,
    keywords: BTreeSet<String>,
    traits: BTreeSet<String>,
    origin: GrantOrigin,
    definitions: Vec<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::game::internal) struct EffectiveAbility {
    pub definition: super::admission::PlannedAbility,
    pub grant: Option<GrantOrigin>,
}

impl From<super::admission::PlannedAbility> for EffectiveAbility {
    fn from(definition: super::admission::PlannedAbility) -> Self {
        Self {
            definition,
            grant: None,
        }
    }
}

impl Deref for EffectiveAbility {
    type Target = super::admission::PlannedAbility;
    fn deref(&self) -> &Self::Target {
        &self.definition
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(in crate::game) struct KeywordProvider {
    pub holder: String,
    pub generation: u64,
    pub card: String,
    pub span: SourceSpan,
    pub ability: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(in crate::game) enum GrantOrigin {
    Installed {
        provider: KeywordProvider,
        execution: u64,
        instruction: u64,
    },
    Continuous {
        provider: KeywordProvider,
        effect: u64,
        through: Option<Box<Self>>,
    },
}

impl GrantOrigin {
    pub(in crate::game::internal) fn public_stamp(&self) -> Value {
        match self {
            Self::Installed {
                execution,
                instruction,
                ..
            } => json!({"execution":execution,"instruction":instruction}),
            // Continuous providers are current public field objects; a departed installer stays opaque.
            Self::Continuous {
                provider,
                effect,
                through,
            } => json!({
                "provider":provider.holder,"generation":provider.generation,"effect":effect,
                "through":through.as_ref().map(|origin| origin.public_stamp()),
            }),
        }
    }

    pub(in crate::game::internal) fn drain_ability(
        &self,
    ) -> Result<super::admission::PlannedAbility> {
        let provider = self.provider();
        super::admission::drain_ability(
            AbilityId(provider.ability),
            ScopeId(provider.ability),
            InstructionId(1),
            &provider.span,
        )
    }

    pub(in crate::game::internal) const fn provider(&self) -> &KeywordProvider {
        match self {
            Self::Installed { provider, .. } | Self::Continuous { provider, .. } => provider,
        }
    }
}

fn grants_drain(effect: &Effect) -> bool {
    let Effect::Continuous {
        patch: CharacteristicPatch::GrantAbility { abilities },
        ..
    } = effect
    else {
        return false;
    };
    abilities.iter().any(|ability| {
        matches!(
            ability,
            GrantedAbility::Keyword {
                keyword: KeywordId::Drain
            }
        )
    })
}

/// The key a granted ability's instance is numbered under while its holder stays the same object.
pub(in crate::game::internal) fn granted_instance_key(
    holder: &str,
    reference: ObjectRef,
    origin: &GrantOrigin,
    definition: AbilityId,
) -> super::card::GrantedInstanceKey {
    (
        holder.into(),
        reference.generation.0,
        origin.clone(),
        definition,
    )
}

#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "Only supported intrinsic keywords can be granted."
)]
pub(super) const fn keyword(keyword: KeywordId) -> Option<&'static str> {
    match keyword {
        KeywordId::Ward => Some("guard"),
        KeywordId::Aura => Some("aura"),
        KeywordId::Storm => Some("storm"),
        KeywordId::Rush => Some("rush"),
        KeywordId::Bane => Some("bane"),
        KeywordId::Drain => Some("drain"),
        KeywordId::Intimidate => Some("intimidate"),
        KeywordId::Assail => Some("assail"),
        _ => None,
    }
}

#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "The fixed Drive grant extends ordinary keyword names."
)]
const fn drive_keyword(id: KeywordId) -> Option<&'static str> {
    match id {
        KeywordId::Drive => Some("drive"),
        KeywordId::SingleDrive => Some("single_drive"),
        _ => keyword(id),
    }
}

pub(super) fn check_action(action: &Action) -> Result<()> {
    if let Action::Modify {
        patch: CharacteristicPatch::AddTrait { trait_id },
        expires,
        source,
        ..
    } = action
    {
        if trait_id.0.is_empty()
            || *source != (EffectReference::CurrentInstallation {})
            || expires.anchor != (TimeAnchor::Installation {})
            || expires.usage.is_some()
            || !expires.intervals.is_empty()
            || expires.end != (DurationEnd::NoTemporalExpiry {})
        {
            return Err(unsupported("fixed trait grant"));
        }
        return Ok(());
    }
    let Action::Grant {
        abilities,
        duration,
        provider,
        ..
    } = action
    else {
        return Ok(());
    };
    let supported_keywords = !abilities.is_empty()
        && abilities.iter().all(|ability| match ability {
            GrantedAbility::Keyword { keyword: id } => keyword(*id).is_some(),
            GrantedAbility::Definition { ability } => supported_definition(ability),
        });
    let current_provider = matches!(&provider.provider, ObjectView::Current { object }
        if object.as_ref() == &ObjectOperand::SourceHolder {});
    let valid_interval = match duration.intervals.as_slice() {
        [] => {
            matches!(
                duration.end,
                DurationEnd::NoTemporalExpiry {} | DurationEnd::CurrentTurnEnd {}
            ) || controller_next_turn_start(&duration.end)
        }
        [Interval::DuringNextTurn { player }] => {
            matches!(&duration.end, DurationEnd::NextTurnEnd { player: end } if player == end)
        }
        _ => false,
    };
    let fixed_duration = duration.anchor == (TimeAnchor::Installation {})
        && duration.usage.is_none()
        && valid_interval;
    if !supported_keywords {
        return Err(unsupported("granted definition event or keyword"));
    }
    if !current_provider || !fixed_duration {
        return Err(unsupported("fixed keyword grant"));
    }
    Ok(())
}

pub(super) fn supported_definition(ability: &Ability) -> bool {
    if ability.kind == AbilityKind::Activated {
        return ability.active_zones == [ZoneKind::Field]
            && matches!(ability.source.origin, AbilityOrigin::Printed { .. })
            && (ability.qualification == AbilityQualification::Ordinary
                || (ability.qualification == AbilityQualification::UnionBurst
                    && ability.play.is_some()
                    && ability.trigger.is_none()
                    && ability.event_captures.is_empty()
                    && ability.declarations.is_empty()));
    }
    if ability.kind == AbilityKind::Static {
        return ability.active_zones == [ZoneKind::Field] || static_cost(ability);
    }
    // The closed trigger grammar supplies the nested entry's private-read proof.
    ability.kind == AbilityKind::Triggered
        && ability.qualification == AbilityQualification::Ordinary
        && (ability.active_zones == [ZoneKind::Field]
            || super::card::triggers::phase_in_zone(ability, ZoneKind::Ex))
        && (matches!(
            ability.trigger.as_ref().map(|trigger| &trigger.on),
            Some(TriggerCondition::Event {
                pattern: EventPattern::Attack { .. }
                    | EventPattern::Play { .. }
                    | EventPattern::Phase { .. }
                    | EventPattern::LeaveField { .. }
                    | EventPattern::Damage { .. }
            })
        ) || (ability.active_zones == [ZoneKind::Field]
            && ability.trigger.as_ref().is_some_and(|trigger| {
                let TriggerCondition::Event {
                    pattern: EventPattern::EnterEx { binding, predicate },
                } = &trigger.on
                else {
                    return false;
                };
                let Some(filter) = SubjectFilter::parse(SubjectFields::Ex(*binding), predicate)
                else {
                    return false;
                };
                let Some(name) = filter.name.clone().filter(|name| !name.0.is_empty()) else {
                    return false;
                };
                filter
                    == SubjectFilter {
                        own: Some(true),
                        name: Some(name),
                        ..SubjectFilter::default()
                    }
            })))
}

// The shared delta helper checks effect shape; this additionally closes the ability header.
pub(super) fn static_cost(ability: &Ability) -> bool {
    ability.kind == AbilityKind::Static
        && ability.active_zones == [ZoneKind::Ex, ZoneKind::Resolution]
        && ability.qualification == AbilityQualification::Ordinary
        && matches!(ability.source.origin, AbilityOrigin::Printed { .. })
        && ability.source.holder == (ObjectOperand::SourceHolder {})
        && ability.source.controller == (PlayerRef::Controller {})
        && ability.event_captures.is_empty()
        && ability.play.is_none()
        && ability.trigger.is_none()
        && ability.body.is_none()
        && matches!(ability.declarations.as_slice(), [effect] if granted_cost::delta(effect).is_some())
}

impl Game {
    pub(super) fn granted_text_origin(
        &self,
        holder: &str,
        origin: &GrantOrigin,
    ) -> Result<Option<super::observation::EffectOrigin>> {
        use super::observation::{EffectOrigin, SourceIdentity};
        let generation = self.object(holder)?.generation;
        let (record, giver) = match origin {
            GrantOrigin::Installed { .. } => {
                let Some(grant) = self
                    .state
                    .ir_keywords
                    .get(holder)
                    .filter(|state| state.generation == generation)
                    .and_then(|state| state.grants.iter().find(|grant| &grant.origin == origin))
                else {
                    return Ok(None);
                };
                (
                    grant.origin_record.clone(),
                    grant.origin_record.giver().cloned(),
                )
            }
            GrantOrigin::Continuous {
                provider, through, ..
            } => {
                let giver = SourceIdentity::holder(self, &provider.holder, provider.generation);
                let record = if let Some(through) = through {
                    let Some(record) = self.granted_text_origin(&provider.holder, through)? else {
                        return Ok(None);
                    };
                    record
                } else {
                    let record = EffectOrigin::definition(
                        self,
                        &provider.holder,
                        provider.generation,
                        &provider.card,
                        &provider.span,
                    )?;
                    let Some(record) = giver.clone().and_then(|identity| record.printed(identity))
                    else {
                        return Ok(None);
                    };
                    record
                };
                (record, giver)
            }
        };
        Ok(Some(
            record.granted(giver).for_holder(self, holder, generation),
        ))
    }

    pub(super) fn runtime_text_origin(
        &self,
        source: RuntimeAbilitySource,
        snapshot: &super::source::SourceSnapshot,
    ) -> Result<Option<super::observation::EffectOrigin>> {
        if let Some(((holder, _, origin, _), _)) =
            self.card_runtime.keyword_instances.get().iter().find(
                |((holder, generation, _, definition), instance)| {
                    **instance == source.instance
                        && *generation == source.holder.generation.0
                        && *definition == source.definition
                        && self.state.ir_objects.get(holder) == Some(&source.holder.id.0)
                },
            )
        {
            return Ok(self
                .granted_text_origin(holder, origin)?
                .map(|origin| origin.with_emitter(snapshot.identity().cloned())));
        }
        // Only the registered printed instance can prove Printed; missing grants cannot.
        let Some(((slot, generation, printing, face, definition), _)) =
            self.card_runtime.instances.get().iter().find(
                |((slot, generation, _, _, definition), instance)| {
                    **instance == source.instance
                        && *generation == source.holder.generation.0
                        && *definition == source.definition
                        && self
                            .state
                            .objects
                            .id_at(*slot)
                            .and_then(|holder| self.state.ir_objects.get(holder))
                            == Some(&source.holder.id.0)
                },
            )
        else {
            return Ok(None);
        };
        let holder = self.slot_id(*slot)?;
        let card = self
            .catalog
            .printing_number(*printing)
            .ok_or_else(|| invalid("unknown printing"))?;
        let Some(identity) = snapshot
            .identity()
            .filter(|identity| u64::try_from(*face).is_ok_and(|face| identity.matches(card, face)))
        else {
            return Ok(None);
        };
        let Some(ability) = self
            .card_runtime
            .definitions
            .cards
            .get(card)
            .and_then(|program| {
                program
                    .card()
                    .abilities
                    .iter()
                    .find(|ability| ability.node.id == *definition)
            })
        else {
            return Ok(None);
        };
        Ok(super::observation::EffectOrigin::definition(
            self,
            holder,
            *generation,
            card,
            &ability.source,
        )?
        .printed(identity.clone()))
    }

    /// Borrows the printed traits unless an active grant adds some.
    pub(in crate::game) fn card_traits(
        &self,
        holder: impl Locate,
    ) -> Result<Cow<'_, BTreeSet<String>>> {
        let holder = self.locate(holder)?;
        let object = self.object(holder)?;
        let printed = self
            .printed_face(object)?
            .traits
            .as_ref()
            .map_err(Clone::clone)?;
        let Some(state) = self
            .state
            .ir_keywords
            .get(self.slot_id(holder)?)
            .filter(|state| object.zone == "field" && state.generation == object.generation)
        else {
            return Ok(Cow::Borrowed(printed));
        };
        let mut granted = state
            .grants
            .iter()
            .filter(|grant| grant.active())
            .flat_map(|grant| &grant.traits)
            .peekable();
        if granted.peek().is_none() {
            return Ok(Cow::Borrowed(printed));
        }
        let mut traits = printed.clone();
        traits.extend(granted.cloned());
        Ok(Cow::Owned(traits))
    }

    /// `card_traits` as a list, sharing the printed one when no active grant adds a trait.
    pub(in crate::game) fn card_trait_list(&self, holder: impl Locate) -> Result<Arc<[String]>> {
        let holder = self.locate(holder)?;
        Ok(match self.card_traits(holder)? {
            Cow::Borrowed(_) => Arc::clone(&self.printed_face(self.object(holder)?)?.trait_list),
            Cow::Owned(traits) => traits.into_iter().collect(),
        })
    }

    pub(in crate::game::internal) fn internal_has_granted_definitions(&self) -> bool {
        self.card_runtime.definitions.grants_definition
            || self.state.ir_keywords.values().any(|state| {
                state.grants.iter().any(|grant| {
                    !grant.definitions.is_empty() || grant.keywords.contains("single_drive")
                })
            })
    }

    pub(in crate::game::internal) fn internal_has_local_definitions(
        &self,
        holder: impl Locate,
    ) -> bool {
        if self.state.ir_keywords.is_empty() {
            return false;
        }
        let Ok(holder) = self.locate(holder) else {
            return false;
        };
        let (Ok(id), Ok(object)) = (self.slot_id(holder), self.object(holder)) else {
            return false;
        };
        self.state.ir_keywords.get(id).is_some_and(|state| {
            object.generation == state.generation
                && state.grants.iter().any(|grant| {
                    !grant.definitions.is_empty() || grant.keywords.contains("single_drive")
                })
        })
    }

    pub(in crate::game::internal) fn internal_local_abilities(
        &self,
        holder: impl Locate,
    ) -> Result<Shared<EffectiveAbility>> {
        let holder = self.locate(holder)?;
        memoized(
            self.content(),
            holder,
            |facts| &mut facts.local,
            || {
                let printed = self
                    .printed_set(holder)?
                    .map_or_else(Shared::empty, |set| set.local().clone());
                let mut granted = Vec::new();
                self.granted_local_abilities(holder, |_| true, &mut granted)?;
                if granted.is_empty() {
                    return Ok(printed);
                }
                let mut all = printed.to_vec();
                all.append(&mut granted);
                Ok(Shared::new(all))
            },
        )
    }

    fn local_abilities_matching(
        &self,
        holder: ObjectSlot,
        include: impl Fn(&Ability) -> bool + Copy,
    ) -> Result<Vec<EffectiveAbility>> {
        let mut result = self
            .printed_ability_plans_matching(holder, include)?
            .map(|definition| EffectiveAbility {
                definition,
                grant: None,
            })
            .collect::<Vec<_>>();
        self.granted_local_abilities(holder, include, &mut result)?;
        Ok(result)
    }

    /// Appends the abilities granted to the holder by keyword grants, after its printed ones.
    fn granted_local_abilities(
        &self,
        holder: ObjectSlot,
        include: impl Fn(&Ability) -> bool + Copy,
        result: &mut Vec<EffectiveAbility>,
    ) -> Result<()> {
        let object = self.object(holder)?;
        let zone = match object.zone.as_str() {
            "field" => ZoneKind::Field,
            "ex" => ZoneKind::Ex,
            "resolution" => ZoneKind::Resolution,
            _ => return Ok(()),
        };
        if let Some(state) = self
            .state
            .ir_keywords
            .get(self.slot_id(holder)?)
            .filter(|state| state.generation == object.generation)
        {
            for grant in state.grants.iter().filter(|grant| grant.active()) {
                if self.internal_suppresses_grant(holder, &grant.origin) {
                    continue;
                }
                if zone == ZoneKind::Field && grant.keywords.contains("single_drive") {
                    let provider = grant.origin.provider();
                    let definition = super::admission::drive_ability(
                        KeywordId::SingleDrive,
                        AbilityId(provider.ability),
                        ScopeId(provider.ability),
                        InstructionId(1),
                        &provider.span,
                    )?;
                    if include(&definition.node) {
                        result.push(EffectiveAbility {
                            definition,
                            grant: Some(grant.origin.clone()),
                        });
                    }
                }
                for definition in &grant.definitions {
                    let ability = self
                        .card_runtime
                        .granted_definitions
                        .get(&(grant.origin.provider().card.clone(), AbilityId(*definition)))
                        .ok_or_else(|| invalid("missing installed definition"))?;
                    if !ability.node.active_zones.contains(&zone) || !include(&ability.node) {
                        continue;
                    }
                    result.push(EffectiveAbility {
                        definition: ability.clone(),
                        grant: Some(grant.origin.clone()),
                    });
                }
            }
        }
        Ok(())
    }

    pub(in crate::game::internal) fn internal_effective_abilities(
        &self,
        holder: impl Locate,
    ) -> Result<Shared<EffectiveAbility>> {
        let holder = self.locate(holder)?;
        memoized(
            self.content(),
            holder,
            |facts| &mut facts.effective,
            || {
                if self.treasure_abilities_inactive(holder)? {
                    return Ok(Shared::empty());
                }
                let local = self.internal_local_abilities(holder)?;
                // Printed abilities alone, nothing granted: the admitted variant's effective list,
                // with the same reads and failures as the general path below.
                if let Some(set) = self.printed_set(holder)?
                    && local.ptr_eq(set.local())
                {
                    let static_grants = self.internal_static_grants(holder)?;
                    if !static_grants
                        .iter()
                        .any(|(ability, _)| matches!(ability, GrantedAbility::Definition { .. }))
                    {
                        self.internal_ub_enabled(holder)?;
                        return Ok(set.effective().clone());
                    }
                }
                self.effective_with_static_grants(holder, local.to_vec(), |_| true)
                    .map(Shared::new)
            },
        )
    }

    pub(in crate::game::internal) fn effective_abilities_matching(
        &self,
        holder: impl Locate,
        include: impl Fn(&Ability) -> bool + Copy,
    ) -> Result<Vec<EffectiveAbility>> {
        let holder = self.locate(holder)?;
        if self.treasure_abilities_inactive(holder)? {
            return Ok(Vec::new());
        }
        let local = self.local_abilities_matching(holder, include)?;
        self.effective_with_static_grants(holder, local, include)
    }

    fn effective_with_static_grants(
        &self,
        holder: ObjectSlot,
        mut result: Vec<EffectiveAbility>,
        include: impl Fn(&Ability) -> bool + Copy,
    ) -> Result<Vec<EffectiveAbility>> {
        for (ability, origin) in &self.internal_static_grants(holder)? {
            if let GrantedAbility::Definition { ability } = ability
                && include(ability)
            {
                result.push(EffectiveAbility {
                    definition: self
                        .card_runtime
                        .definitions
                        .cards
                        .get(&origin.provider().card)
                        .ok_or_else(|| invalid("missing static grant provider"))?
                        .granted(
                            AbilityId(origin.provider().ability),
                            &Located {
                                node: (**ability).clone(),
                                source: origin.provider().span.clone(),
                            },
                        )?,
                    grant: Some(origin.clone()),
                });
            }
        }
        let ub_enabled = self.internal_ub_enabled(holder)?;
        result.retain(|ability| {
            ability.node.qualification != AbilityQualification::UnionBurst || ub_enabled
        });
        Ok(result
            .into_iter()
            .flat_map(|ability| {
                let grant = ability.grant;
                ability
                    .definition
                    .event_alternatives()
                    .map(move |definition| EffectiveAbility {
                        definition,
                        grant: grant.clone(),
                    })
            })
            .collect())
    }

    pub(in crate::game::internal) fn internal_effective_source(
        &mut self,
        holder: &str,
        ability: &EffectiveAbility,
    ) -> Result<RuntimeAbilitySource> {
        match &ability.grant {
            Some(origin) => self.internal_definition_source(holder, origin, ability.node.id),
            None => self.internal_card_source(
                holder,
                ability.node.id,
                super::player_id(&self.object(holder)?.controller)?,
            ),
        }
    }

    pub(in crate::game::internal) fn activation_text_source(
        &self,
        holder: &str,
        ability: &EffectiveAbility,
        perspective: Viewer,
    ) -> Result<Option<EffectSource>> {
        Ok(self
            .activation_text_origin(holder, ability)?
            .observed(self, perspective))
    }

    pub(in crate::game::internal) fn activation_text_origin(
        &self,
        holder: &str,
        ability: &EffectiveAbility,
    ) -> Result<super::observation::EffectOrigin> {
        use super::observation::{EffectOrigin, SourceIdentity};
        let origin = if let Some(origin) = &ability.grant {
            self.granted_text_origin(holder, origin)?
        } else {
            let slot = self.locate(holder)?;
            let generation = self.object(slot)?.generation;
            let (card, _) = self.internal_effective_print(slot)?;
            let record = EffectOrigin::definition(
                self,
                holder,
                generation,
                &card,
                &ability.definition.located().source,
            )?;
            SourceIdentity::holder(self, slot, generation)
                .and_then(|identity| record.printed(identity))
        };
        origin
            .ok_or_else(|| {
                crate::EngineFailure::Invariant("effective ability has no text origin".into())
            })?
            .require_owner()
    }

    pub(in crate::game) fn internal_granted_keywords(
        &self,
        holder: ObjectSlot,
    ) -> Result<BTreeSet<String>> {
        let object = self.object(holder)?;
        Ok(self
            .state
            .ir_keywords
            .get(self.slot_id(holder)?)
            .filter(|state| object.zone == "field" && state.generation == object.generation)
            .into_iter()
            .flat_map(|state| &state.grants)
            .filter(|grant| {
                grant.active() && !self.internal_suppresses_grant(holder, &grant.origin)
            })
            .flat_map(|grant| grant.keywords.iter().cloned())
            .collect())
    }

    pub(super) fn keyword_provider(
        &self,
        holder: &str,
        ability: AbilityId,
    ) -> Result<KeywordProvider> {
        let generation = self.object(holder)?.generation;
        let (card, _) = self.internal_effective_print(holder)?;
        self.keyword_provider_at(holder, generation, card, ability)
    }

    fn keyword_provider_at(
        &self,
        holder: &str,
        generation: u64,
        card: String,
        ability: AbilityId,
    ) -> Result<KeywordProvider> {
        let span = self
            .card_runtime
            .definitions
            .cards
            .get(&card)
            .and_then(|program| {
                program
                    .card()
                    .abilities
                    .iter()
                    .find(|a| a.node.id == ability)
            })
            .map(|ability| ability.source.clone())
            .ok_or_else(|| invalid("keyword grant provider definition"))?;
        Ok(KeywordProvider {
            holder: holder.into(),
            generation,
            card,
            span,
            ability: ability.0,
        })
    }

    pub(in crate::game::internal) fn internal_payment_dependent_grants(&self) -> Result<bool> {
        for state in self.state.ir_keywords.values() {
            for grant in state.grants.iter().filter(|grant| grant.active()) {
                for id in &grant.definitions {
                    let provider = grant.origin.provider();
                    let definition = self
                        .card_runtime
                        .granted_definitions
                        .get(&(provider.card.clone(), AbilityId(*id)))
                        .ok_or_else(|| invalid("missing exchange observer definition"))?;
                    if super::card::payment_dependent(definition.located()) {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }

    pub(super) fn internal_has_drain_grants(&self) -> bool {
        self.card_runtime.definitions.grants_drain
            || self.state.ir_keywords.values().any(|state| {
                state
                    .grants
                    .iter()
                    .any(|grant| grant.keywords.contains("drain"))
            })
            || self
                .card_runtime
                .granted_definitions
                .values()
                .any(|ability| ability.node.declarations.iter().any(grants_drain))
    }

    pub(super) fn internal_drain_grant(&self, holder: ObjectSlot) -> Result<Option<GrantOrigin>> {
        let object = self.object(holder)?;
        if object.zone != "field" {
            return Ok(None);
        }
        if let Some(origin) = self.installed_drain_grant(holder, object) {
            return Ok(Some(origin.clone()));
        }
        Ok(self
            .internal_static_keyword_grants(holder)?
            .into_iter()
            .find_map(|(keyword, origin)| (keyword == KeywordId::Drain).then_some(origin)))
    }

    pub(in crate::game::internal) fn installed_drain_grant(
        &self,
        holder: ObjectSlot,
        object: &Object,
    ) -> Option<&GrantOrigin> {
        if self.state.ir_keywords.is_empty() {
            return None;
        }
        let state = self.state.ir_keywords.get(self.slot_id(holder).ok()?)?;
        if state.generation != object.generation {
            return None;
        }
        state.grants.iter().find_map(|grant| {
            (grant.active()
                && grant.keywords.contains("drain")
                && !self.internal_suppresses_grant(holder, &grant.origin))
            .then_some(&grant.origin)
        })
    }

    pub(super) fn internal_granted_drain_source(
        &mut self,
        holder: &str,
        origin: &GrantOrigin,
    ) -> Result<RuntimeAbilitySource> {
        self.internal_definition_source(holder, origin, AbilityId(origin.provider().ability))
    }

    fn internal_definition_source(
        &mut self,
        holder: &str,
        origin: &GrantOrigin,
        definition: AbilityId,
    ) -> Result<RuntimeAbilitySource> {
        let reference = self.internal_current_reference(holder)?;
        let key = granted_instance_key(holder, reference, origin, definition);
        let instance = if let Some(instance) = self.card_runtime.keyword_instances.get().get(&key) {
            *instance
        } else {
            let next = self
                .card_runtime
                .next_instance
                .value()
                .checked_add(1)
                .ok_or_else(|| invalid("ability instances exhausted"))?;
            let instance = AbilityInstanceId(next);
            *self.card_runtime.next_instance_mut() = next;
            Arc::make_mut(self.card_runtime.keyword_instances_mut()).insert(key, instance);
            instance
        };
        let source = RuntimeAbilitySource {
            holder: reference,
            instance,
            controller: super::player_id(&self.object(holder)?.controller)?,
            definition,
        };
        Ok(source)
    }

    fn ability_text_authority(&self, source: RuntimeAbilitySource) -> RuntimeAbilitySource {
        // Callback admission rejects nested Delay actions, so one parent reaches the text authority.
        // Widening that boundary requires retaining the root across callback lifetimes first.
        self.delayed_parent(source.instance).unwrap_or(source)
    }

    pub(super) fn installed_effect_provider(
        &self,
        execution: &Execution,
    ) -> Result<KeywordProvider> {
        let source = execution
            .ability
            .ok_or_else(|| invalid("effect without ability source"))?;
        let authority = self.ability_text_authority(source);
        if let Some(((_, _, origin, _), _)) = self
            .card_runtime
            .keyword_instances
            .get()
            .iter()
            .find(|(_, instance)| **instance == authority.instance)
        {
            return Ok(origin.provider().clone());
        }
        self.installed_keyword_provider(execution)
    }

    pub(in crate::game::internal) fn runtime_source_printing(
        &self,
        source: RuntimeAbilitySource,
    ) -> Result<String> {
        let authority = self.ability_text_authority(source);
        if let Some(((_, _, origin, _), _)) = self
            .card_runtime
            .keyword_instances
            .get()
            .iter()
            .find(|(_, instance)| **instance == authority.instance)
        {
            return Ok(origin.provider().card.clone());
        }
        self.card_runtime
            .instances
            .get()
            .iter()
            .find_map(|((_, _, printing, _, _), instance)| {
                (*instance == authority.instance).then_some(*printing)
            })
            .and_then(|printing| self.catalog.printing_number(printing))
            .map(str::to_owned)
            .ok_or_else(|| invalid("ability source printing unavailable"))
    }

    fn installed_keyword_provider(&self, execution: &Execution) -> Result<KeywordProvider> {
        let callback = execution
            .ability
            .ok_or_else(|| invalid("keyword grant without ability source"))?;
        let authority = self.ability_text_authority(callback);
        let provider_card = self.runtime_source_printing(authority)?;
        self.keyword_provider_at(
            &execution.context.source,
            authority.holder.generation.0,
            provider_card,
            authority.definition,
        )
    }

    pub(super) fn internal_grant(
        &mut self,
        execution: &mut Execution,
        instruction: &Instruction,
    ) -> Result<()> {
        check_action(&instruction.action)?;
        self.install_instruction_grant(execution, instruction, keyword)
    }

    pub(super) fn internal_drive_grant(
        &mut self,
        execution: &mut Execution,
        instruction: &Instruction,
    ) -> Result<()> {
        let Action::RideDrive {
            subject,
            operation: RideDriveOperation::GainDrive {},
            usage: UsageReference::CurrentRulePermission,
        } = &instruction.action
        else {
            return Err(unsupported("implicit Drive grant"));
        };
        let mut grant = instruction.clone();
        grant.action = Action::Grant {
            subjects: Selector::Objects {
                objects: vec![subject.clone()],
            },
            abilities: vec![KeywordId::Drive, KeywordId::SingleDrive, KeywordId::Rush]
                .into_iter()
                .map(|keyword| GrantedAbility::Keyword { keyword })
                .collect(),
            duration: Duration {
                end: DurationEnd::NoTemporalExpiry {},
                anchor: TimeAnchor::Installation {},
                usage: None,
                intervals: vec![],
            },
            provider: TextProvider {
                provider: ObjectView::Current {
                    object: Box::new(ObjectOperand::SourceHolder {}),
                },
                face: super::card::printed_origin(&instruction.source.origin)?
                    .0
                    .clone(),
                ability: execution
                    .ability
                    .ok_or_else(|| invalid("Drive gain source"))?
                    .definition,
            },
        };
        self.install_instruction_grant(execution, &grant, drive_keyword)
    }

    fn install_instruction_grant(
        &mut self,
        execution: &mut Execution,
        instruction: &Instruction,
        keyword_name: fn(KeywordId) -> Option<&'static str>,
    ) -> Result<()> {
        let (subjects, abilities, duration, traits) = match &instruction.action {
            Action::Grant {
                subjects,
                abilities,
                duration,
                ..
            } => (subjects, abilities.as_slice(), duration, BTreeSet::new()),
            Action::Modify {
                subjects,
                patch: CharacteristicPatch::AddTrait { trait_id },
                expires,
                ..
            } => (
                subjects,
                [].as_slice(),
                expires,
                BTreeSet::from([trait_id.0.clone()]),
            ),
            _ => return Err(unsupported("grant instruction")),
        };
        let end = EffectEnd::at(self, execution, &duration.end)?;
        let interval = duration
            .intervals
            .first()
            .map(|interval| TurnInterval::at(self, execution, interval))
            .transpose()?;
        let provider = self.installed_keyword_provider(execution)?;
        let origin = GrantOrigin::Installed {
            provider,
            execution: execution.id.0,
            instruction: instruction.id.0,
        };
        let keywords = abilities
            .iter()
            .filter_map(|ability| {
                let GrantedAbility::Keyword { keyword: id } = ability else {
                    return None;
                };
                Some(
                    keyword_name(*id)
                        .map(str::to_owned)
                        .ok_or_else(|| unsupported("unsupported keyword grant")),
                )
            })
            .collect::<Result<BTreeSet<_>>>()?;
        let definitions =
            self.install_granted_definitions(execution, instruction, abilities, &origin)?;
        let trait_grant = !traits.is_empty();
        let grant = KeywordGrant {
            origin_record: super::observation::EffectOrigin::capture(
                self,
                execution,
                &instruction.source,
            )?,
            end,
            interval,
            keywords,
            traits,
            origin,
            definitions,
        };
        let installed = self.install_grant(execution, subjects, &grant)?;
        let outcome = if trait_grant {
            let effect = if installed.is_empty() {
                None
            } else {
                let id = EffectId(self.state.next_ir_effect);
                self.state.next_ir_effect = self
                    .state
                    .next_ir_effect
                    .checked_add(1)
                    .ok_or_else(|| invalid("trait effect identities exhausted"))?;
                self.take_ir_epoch("trait commit identities exhausted")?;
                Some(id)
            };
            InstructionOutcome::Modified {
                effect,
                subjects: installed,
            }
        } else {
            InstructionOutcome::Granted(installed)
        };
        execution.receipts.insert(instruction.receipt, outcome);
        Ok(())
    }

    fn install_granted_definitions(
        &mut self,
        execution: &Execution,
        instruction: &Instruction,
        abilities: &[GrantedAbility],
        origin: &GrantOrigin,
    ) -> Result<Vec<u64>> {
        let mut definitions = vec![];
        for ability in abilities {
            if let GrantedAbility::Definition { ability } = ability {
                definitions.push(ability.id.0);
                self.card_runtime.granted_definitions.insert(
                    (origin.provider().card.clone(), ability.id),
                    execution
                        .plan
                        .as_ref()
                        .ok_or_else(|| invalid("grant execution has no admitted plan"))?
                        .granted(
                            Some(instruction),
                            &Located {
                                node: *ability.clone(),
                                source: origin.provider().span.clone(),
                            },
                        )?,
                );
            }
        }
        Ok(definitions)
    }

    fn install_grant(
        &mut self,
        execution: &Execution,
        subjects: &Selector,
        grant: &KeywordGrant,
    ) -> Result<Vec<ObjectRef>> {
        let mut installed = vec![];
        let mut seen = BTreeSet::new();
        for member in execution.objects(self, subjects)? {
            if !seen.insert((member.id, member.generation)) {
                continue;
            }
            let id = execution.object_id(member)?.to_owned();
            let object = self.object(&id)?;
            if object.generation != member.generation.0 {
                continue;
            }
            if !matches!(object.zone.as_str(), "field" | "ex") {
                if !grant.definitions.is_empty() {
                    return Err(unsupported("definition grant requires Field or EX"));
                }
                continue;
            }
            if !grant.traits.is_empty()
                && (object.zone != "field" || !self.object_type(&id)?.contains("フォロワー"))
            {
                return Err(unsupported("trait subjects must be field followers"));
            }
            if !grant.definitions.is_empty() {
                // A granted definition needs the receiver's ordinary ability authority too.
                self.internal_printed_abilities(&id)?;
            }
            let generation = object.generation;
            let state = Arc::make_mut(&mut self.state.ir_keywords)
                .entry(id)
                .or_insert_with(|| KeywordState {
                    generation,
                    grants: vec![],
                });
            if state.generation != generation {
                *state = KeywordState {
                    generation,
                    grants: vec![],
                };
            }
            state.grants.push(grant.clone());
            installed.push(member);
        }
        Ok(installed)
    }

    pub(in crate::game::internal) fn internal_grants_rule_carry(
        &mut self,
        holder: &str,
        before: u64,
    ) -> Result<()> {
        let generation = self.object(holder)?.generation;
        // Forks share the table: only a carried state unshares it.
        if self
            .state
            .ir_keywords
            .get(holder)
            .is_some_and(|state| state.generation == before)
            && let Some(state) = Arc::make_mut(&mut self.state.ir_keywords).get_mut(holder)
        {
            state.generation = generation;
        }
        Ok(())
    }

    pub(in crate::game::internal) fn internal_static_origin(
        &self,
        holder: &str,
        located: &EffectiveAbility,
        effect: u64,
    ) -> Result<GrantOrigin> {
        let provider = if let Some(origin) = &located.grant {
            KeywordProvider {
                holder: holder.into(),
                generation: self.object(holder)?.generation,
                card: origin.provider().card.clone(),
                span: located.source.clone(),
                ability: located.node.id.0,
            }
        } else {
            self.keyword_provider(holder, located.node.id)?
        };
        Ok(GrantOrigin::Continuous {
            provider,
            effect,
            through: located.grant.clone().map(Box::new),
        })
    }

    pub(in crate::game::internal) fn internal_granted_cost_active(
        &self,
        holder: Option<&str>,
    ) -> bool {
        self.state.ir_keywords.iter().any(|(id, state)| {
            holder.is_none_or(|holder| holder == id)
                && self.state.objects.get(id).is_some_and(|object| {
                    state.generation == object.generation
                        && matches!(object.zone.as_str(), "ex" | "resolution")
                })
                && state
                    .grants
                    .iter()
                    .filter(|grant| grant.active())
                    .any(|grant| {
                        grant.definitions.iter().any(|definition| {
                            self.card_runtime
                                .granted_definitions
                                .get(&(
                                    grant.origin.provider().card.clone(),
                                    AbilityId(*definition),
                                ))
                                .is_some_and(|ability| static_cost(&ability.node))
                        })
                    })
        })
    }

    // `intrinsic_play_unaffordable` must rule out every play-cost input read here.
    pub(in crate::game::internal) fn internal_granted_play_delta(
        &self,
        holder: &str,
    ) -> Result<i64> {
        let object = self.object(holder)?;
        if !matches!(object.zone.as_str(), "ex" | "resolution") {
            return Ok(0);
        }
        let mut delta = 0_i64;
        if let Some(state) = self
            .state
            .ir_keywords
            .get(holder)
            .filter(|state| state.generation == object.generation)
        {
            for grant in state.grants.iter().filter(|grant| grant.active()) {
                for id in &grant.definitions {
                    let ability = self
                        .card_runtime
                        .granted_definitions
                        .get(&(grant.origin.provider().card.clone(), AbilityId(*id)))
                        .ok_or_else(|| invalid("missing granted cost definition"))?;
                    if !static_cost(&ability.node) {
                        continue;
                    }
                    for effect in &ability.node.declarations {
                        if let Some(amount) = granted_cost::delta(effect) {
                            delta = delta
                                .checked_add(amount)
                                .ok_or_else(|| invalid("granted play cost overflow"))?;
                        }
                    }
                }
            }
        }
        Ok(delta)
    }

    pub(in crate::game) fn internal_keywords_begin_turn(&mut self) -> Result<()> {
        let turn = self.state.schedule.current()?;
        let player = super::player_id(self.active())?.seat;
        Arc::make_mut(&mut self.state.ir_keywords).retain(|_, state| {
            state.grants.retain_mut(|grant| {
                if grant.end.expires_at_start(turn, player) {
                    return false;
                }
                grant.end.begin(turn, player);
                if let Some(interval) = grant.interval.as_mut() {
                    interval.begin(turn, player);
                }
                true
            });
            !state.grants.is_empty()
        });
        Ok(())
    }

    pub(in crate::game) fn internal_keywords_end_turn(&mut self, turn: u64) {
        Arc::make_mut(&mut self.state.ir_keywords).retain(|_, state| {
            state.grants.retain_mut(|grant| {
                if let Some(interval) = grant.interval.as_mut() {
                    interval.finish(turn);
                }
                grant.end != EffectEnd::Turn(turn)
                    && grant.interval.is_none_or(TurnInterval::pending)
            });
            !state.grants.is_empty()
        });
    }
}

impl Game {
    pub(super) fn internal_suppression_origins(
        &self,
        holder: &str,
    ) -> Result<BTreeSet<GrantOrigin>> {
        let object = self.object(holder)?;
        let mut origins = self
            .state
            .ir_keywords
            .get(holder)
            .filter(|state| state.generation == object.generation)
            .into_iter()
            .flat_map(|state| &state.grants)
            .filter(|grant| grant.active())
            .map(|grant| grant.origin.clone())
            .collect::<BTreeSet<_>>();
        origins.extend(
            self.internal_unfiltered_static_grants(holder)?
                .iter()
                .map(|(_, origin)| origin.clone()),
        );
        origins.extend(self.internal_prevention_grants(holder)?);
        Ok(origins)
    }
}

impl Game {
    pub(super) fn observed_grant_effects(
        &self,
        perspective: Viewer,
        slot: ObjectSlot,
    ) -> Result<Vec<InstalledEffect>> {
        use crate::game::player::observation::GrantedDefinition;
        let holder = self.slot_id(slot)?;
        let object = self.object(slot)?;
        let zone = match object.zone.as_str() {
            "field" => ZoneKind::Field,
            "ex" => ZoneKind::Ex,
            "resolution" => ZoneKind::Resolution,
            _ => return Ok(vec![]),
        };
        let effective = if self
            .state
            .ir_keywords
            .get(holder)
            .filter(|state| state.generation == object.generation)
            .is_some_and(|state| {
                state
                    .grants
                    .iter()
                    .any(|grant| !grant.definitions.is_empty())
            }) {
            self.internal_effective_abilities(slot)?
        } else {
            Shared::empty()
        };
        let mut result = vec![];
        for grant in self
            .state
            .ir_keywords
            .get(holder)
            .filter(|state| state.generation == object.generation)
            .into_iter()
            .flat_map(|state| &state.grants)
        {
            let provider = grant.origin.provider();
            let unsuppressed = !self.internal_suppresses_grant(slot, &grant.origin);
            if !grant.keywords.is_empty() {
                let keywords = grant
                    .keywords
                    .iter()
                    .map(|key| {
                        let name = self.catalog.keyword_name(key);
                        if name.is_empty() {
                            key.clone()
                        } else {
                            name.into()
                        }
                    })
                    .collect();
                result.push(grant.observed(
                    self,
                    perspective,
                    InstalledChange::Grant {
                        keywords,
                        traits: vec![],
                        definitions: vec![],
                    },
                    zone == ZoneKind::Field && unsuppressed,
                )?);
            }
            if !grant.traits.is_empty() {
                result.push(grant.observed(
                    self,
                    perspective,
                    InstalledChange::Grant {
                        keywords: vec![],
                        traits: grant.traits.iter().cloned().collect(),
                        definitions: vec![],
                    },
                    zone == ZoneKind::Field,
                )?);
            }
            for id in &grant.definitions {
                let ability = self
                    .card_runtime
                    .granted_definitions
                    .get(&(provider.card.clone(), AbilityId(*id)))
                    .ok_or_else(|| invalid("missing installed definition"))?;
                let line = match ability.node.source.origin {
                    AbilityOrigin::Printed { line, .. } => line.0,
                    _ => u64::from(provider.span.line),
                };
                result.push(grant.observed(
                    self,
                    perspective,
                    InstalledChange::Grant {
                        keywords: vec![],
                        traits: vec![],
                        definitions: vec![GrantedDefinition {
                            kind: ability.node.kind,
                            line,
                        }],
                    },
                    effective.iter().any(|current| {
                        current.grant.as_ref() == Some(&grant.origin)
                            && current.node.id == ability.node.id
                    }),
                )?);
            }
        }
        Ok(result)
    }
}

impl KeywordGrant {
    fn active(&self) -> bool {
        self.interval.is_none_or(TurnInterval::active)
    }

    fn observed(
        &self,
        game: &Game,
        perspective: Viewer,
        change: InstalledChange,
        active: bool,
    ) -> Result<InstalledEffect> {
        Ok(InstalledEffect {
            source: self.origin_record.observed(game, perspective),
            expires: self.end.observed()?,
            main_live: self.interval.is_none(),
            intervals: self
                .interval
                .map(TurnInterval::observed)
                .transpose()?
                .flatten()
                .into_iter()
                .collect(),
            active: active && self.active(),
            change,
        })
    }
}
