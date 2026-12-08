//! Ability quotas shown in an observation, read without numbering the observed game.
use super::super::grant::{EffectiveAbility, granted_instance_key};
use super::{GrantedInstanceKey, PrintedInstanceKey};
use crate::game::Game;
use crate::game::internal::player_id;
use crate::game::object_table::ObjectIdentities;
use crate::game::player::Viewer;
use crate::game::player::observation::AbilityQuota;
use crate::ir::{AbilityInstanceId, TurnId};
use crate::{Result, invalid};

#[derive(PartialEq, Eq)]
enum InstanceKey {
    Printed(PrintedInstanceKey),
    Granted(Box<GrantedInstanceKey>),
}

/// The instance numbers activation would issue, kept beside the game instead of written into it.
struct InstancePreview {
    next: u64,
    issued: Vec<(InstanceKey, AbilityInstanceId)>,
}

impl InstancePreview {
    /// Mirrors the issuing paths: an existing number, else the next one, once per key.
    fn instance(
        &mut self,
        existing: Option<AbilityInstanceId>,
        key: InstanceKey,
    ) -> Result<AbilityInstanceId> {
        if let Some(instance) = existing {
            return Ok(instance);
        }
        if let Some((_, instance)) = self.issued.iter().find(|(issued, _)| *issued == key) {
            return Ok(*instance);
        }
        let next = self
            .next
            .checked_add(1)
            .ok_or_else(|| invalid("ability instances exhausted"))?;
        self.next = next;
        let instance = AbilityInstanceId(next);
        self.issued.push((key, instance));
        Ok(instance)
    }
}

impl Game {
    pub(in crate::game) fn observed_quotas(
        &self,
        perspective: Viewer,
        holder: &str,
    ) -> Result<Vec<AbilityQuota>> {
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
        // Numbering here would retire this game's derived facts, so the numbers are previewed.
        let identities = self.current_identities()?;
        let mut preview = InstancePreview {
            next: self.card_runtime.next_instance,
            issued: vec![],
        };
        let mut result = vec![];
        for (ability, limit) in abilities {
            let instance = self.previewed_instance(holder, &ability, &identities, &mut preview)?;
            let source_text = self
                .activation_text_source(holder, &ability, perspective)?
                .ok_or_else(|| invalid("unavailable quota provenance"))?;
            result.push(AbilityQuota {
                source: source_text,
                kind: ability.node.kind,
                maximum: limit.maximum.0,
                remaining: self
                    .card_runtime
                    .quota_remaining(instance, TurnId(turn), limit),
                consume_at: limit.consume_at,
            });
        }
        Ok(result)
    }

    /// The instance `internal_effective_source` would return, with the same failures.
    fn previewed_instance(
        &self,
        holder: &str,
        ability: &EffectiveAbility,
        identities: &ObjectIdentities,
        preview: &mut InstancePreview,
    ) -> Result<AbilityInstanceId> {
        if let Some(origin) = &ability.grant {
            let reference = self.current_reference_in(holder, identities)?;
            let key = granted_instance_key(holder, reference, origin, ability.node.id);
            let existing = self.card_runtime.keyword_instances.get(&key).copied();
            let instance = preview.instance(existing, InstanceKey::Granted(Box::new(key)))?;
            player_id(&self.object(holder)?.controller)?;
            Ok(instance)
        } else {
            player_id(&self.object(holder)?.controller)?;
            let slot = self.locate(holder)?;
            let printed = self.printed_holder_in(holder, slot, identities)?;
            let key = printed.key(ability.node.id);
            let existing = self.card_runtime.instances.get(&key).copied();
            preview.instance(existing, InstanceKey::Printed(key))
        }
    }
}
