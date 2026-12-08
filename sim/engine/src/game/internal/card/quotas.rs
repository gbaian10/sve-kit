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
struct InstancePreview<K> {
    next: u64,
    issued: Vec<(K, AbilityInstanceId)>,
}

impl<K: PartialEq> InstancePreview<K> {
    /// Mirrors the issuing paths: an existing number, else the next one, once per key.
    fn instance(
        &mut self,
        existing: Option<AbilityInstanceId>,
        key: K,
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
        preview: &mut InstancePreview<InstanceKey>,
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

#[cfg(test)]
mod tests {
    use super::InstancePreview;
    use crate::catalog::Catalog;
    use crate::game::Game;
    use crate::game::player::Viewer;
    use crate::ir::{AbilityInstanceId, CardProgram, WellFormedCardProgram};
    use alloc::sync::Arc;
    use serde_json::{Value, json};

    const fn preview(next: u64) -> InstancePreview<u8> {
        InstancePreview {
            next,
            issued: vec![],
        }
    }

    #[test]
    fn an_existing_number_is_reused_without_advancing() {
        let mut numbers = preview(7);
        let existing = Some(AbilityInstanceId(3));
        assert_eq!(numbers.instance(existing, 1).unwrap(), AbilityInstanceId(3));
        assert_eq!(numbers.instance(None, 2).unwrap(), AbilityInstanceId(8));
    }

    #[test]
    fn a_repeated_new_key_shares_its_number_even_at_the_last_one() {
        let mut numbers = preview(u64::MAX - 1);
        assert_eq!(
            numbers.instance(None, 1).unwrap(),
            AbilityInstanceId(u64::MAX)
        );
        assert_eq!(
            numbers.instance(None, 1).unwrap(),
            AbilityInstanceId(u64::MAX)
        );
    }

    #[test]
    fn distinct_new_keys_exhaust_the_shared_cursor() {
        let mut numbers = preview(u64::MAX - 1);
        assert_eq!(
            numbers.instance(None, 1).unwrap(),
            AbilityInstanceId(u64::MAX)
        );
        numbers.instance(None, 2).unwrap_err();
    }

    #[test]
    fn a_holder_without_limited_abilities_never_numbers_objects() {
        let snapshot = json!({"number":"plain","faces":[{"name":"plain","card_class":"ニュートラル","card_type":"フォロワー","cost":"1","power":"1","hp":"1","traits":[],"text":null,"sections":[]}]}).to_string();
        let registry = json!({"format":1_u8,"kind":"keyword_registry","rule_names":{}}).to_string();
        let document =
            json!({"format":1_u8,"kind":"fixture_cards","cards":{"plain":{"status":"complete"}}})
                .to_string();
        let catalog = Arc::new(
            Catalog::from_fixture_documents(
                &snapshot,
                &registry,
                &[("plain.yaml".into(), document)],
            )
            .unwrap(),
        );
        let position = json!({
            "history":"none",
            "turn":{"active":"P1","first_player":"P1","phase":"main"},
            "players":{"P1":{"zones":{"field":[{"id":"holder","card":"plain"}]}}}
        });
        let mut game = Game::new(
            catalog,
            &position,
            &Value::Null,
            &Value::Null,
            "quota-empty",
        )
        .unwrap();
        let program = WellFormedCardProgram::check(CardProgram {
            card_play_costs: vec![],
            abilities: vec![],
        })
        .unwrap();
        game.load_internal_card("plain", &program).unwrap();
        game.internal_identities().unwrap();
        // A rewound cursor makes any further numbering fail, as an exhausted one would.
        game.state.next_ir_object = 0;
        game.current_identities().unwrap_err();
        assert_eq!(game.observed_quotas(Viewer::P1, "holder").unwrap(), vec![]);
    }
}
