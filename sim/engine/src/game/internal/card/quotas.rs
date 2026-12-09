//! Ability quotas shown in an observation, read without numbering the observed game.
use super::super::grant::{EffectiveAbility, granted_instance_key};
use super::{GrantedInstanceKey, PrintedInstanceKey};
use crate::game::Game;
use crate::game::internal::player_id;
use crate::game::object_table::{ObjectIdentities, ObjectSlot};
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
    fn instance(
        &mut self,
        existing: Option<AbilityInstanceId>,
        key: impl FnOnce() -> InstanceKey,
    ) -> Result<AbilityInstanceId> {
        if let Some(instance) = existing {
            return Ok(instance);
        }
        let key = key();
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
        slot: ObjectSlot,
    ) -> Result<Vec<AbilityQuota>> {
        let holder = self.slot_id(slot)?;
        let object = self.object(slot)?;
        let turn = self.state.schedule.current()?;
        if !self.player_knows_slot(perspective, slot) || !self.is_object_printing_loaded(object) {
            return Err(invalid("ability quota context unavailable"));
        }
        let effective = self.internal_effective_abilities(slot)?;
        let abilities = effective
            .iter()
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
            next: self.card_runtime.next_instance.value(),
            issued: vec![],
        };
        let mut result = vec![];
        for (ability, limit) in abilities {
            let instance =
                self.previewed_instance(holder, slot, ability, &identities, &mut preview)?;
            let source_text = self
                .activation_text_source(holder, ability, perspective)?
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
        slot: ObjectSlot,
        ability: &EffectiveAbility,
        identities: &ObjectIdentities,
        preview: &mut InstancePreview,
    ) -> Result<AbilityInstanceId> {
        if let Some(origin) = &ability.grant {
            let reference = self.current_reference_in(holder, identities)?;
            let key = granted_instance_key(holder, reference, origin, ability.node.id);
            let existing = self.card_runtime.keyword_instances.get().get(&key).copied();
            let instance = preview.instance(existing, || InstanceKey::Granted(Box::new(key)))?;
            player_id(&self.object(slot)?.controller)?;
            Ok(instance)
        } else {
            player_id(&self.object(slot)?.controller)?;
            let printed = self.printed_holder_in(holder, slot, identities)?;
            let key = printed.key(ability.node.id);
            let existing = self.card_runtime.instances.get().get(&key).copied();
            preview.instance(existing, || InstanceKey::Printed(key))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{InstanceKey, InstancePreview, granted_instance_key};
    use crate::catalog::Catalog;
    use crate::game::Game;
    use crate::game::internal::grant::{GrantOrigin, KeywordProvider};
    use crate::game::player::Viewer;
    use crate::game::player::observation::ObservedZone;
    use crate::ir::{
        AbilityId, AbilityInstanceId, CardProgram, SourceSpan, SpanFields, WellFormedCardProgram,
    };
    use alloc::sync::Arc;
    use serde_json::{Value, json};

    fn printed_key(game: &Game, definition: AbilityId) -> InstanceKey {
        let identities = game.current_identities().unwrap();
        let slot = game.locate("holder").unwrap();
        let printed = game.printed_holder_in("holder", slot, &identities).unwrap();
        InstanceKey::Printed(printed.key(definition))
    }

    #[test]
    fn printed_and_granted_keys_share_the_last_number() {
        let game = plain_game();
        let mut numbers = InstancePreview {
            next: u64::MAX - 1,
            issued: vec![],
        };
        let existing = AbilityInstanceId(3);
        assert_eq!(
            numbers
                .instance(Some(existing), || printed_key(&game, AbilityId(1)))
                .unwrap(),
            existing
        );
        let new_printed = || printed_key(&game, AbilityId(2));
        let last = AbilityInstanceId(u64::MAX);
        assert_eq!(numbers.instance(None, new_printed).unwrap(), last);
        assert_eq!(numbers.instance(None, new_printed).unwrap(), last);

        let origin = GrantOrigin::Installed {
            provider: KeywordProvider {
                holder: "holder".into(),
                generation: 0,
                card: "plain".into(),
                span: SourceSpan::from(SpanFields {
                    card_id: "plain".into(),
                    card_no: "plain".into(),
                    scope: "1".into(),
                    owner: "card".into(),
                    face: "0".into(),
                    field: "text".into(),
                    section: None,
                    line: 1,
                    fragment: None,
                    author_path: String::new(),
                }),
                ability: 1,
            },
            execution: 1,
            instruction: 1,
        };
        let identities = game.current_identities().unwrap();
        let reference = game.current_reference_in("holder", &identities).unwrap();
        let granted = granted_instance_key("holder", reference, &origin, AbilityId(2));
        numbers
            .instance(None, || InstanceKey::Granted(Box::new(granted)))
            .unwrap_err();
    }

    fn plain_game() -> Game {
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
            "players":{
                "P1":{
                    "leader":{"life":20_i32},"pp":{"current":0_i32,"max":0_i32},
                    "zones":{"field":[{"id":"holder","card":"plain"}]}
                },
                "P2":{"leader":{"life":20_i32},"pp":{"current":0_i32,"max":0_i32}}
            }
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
        game
    }

    #[test]
    fn a_holder_without_limited_abilities_reports_empty_quotas_when_numbering_fails() {
        let mut game = plain_game();
        game.internal_identities().unwrap();
        game.state.next_ir_object = 0;
        game.current_identities().unwrap_err();

        let observation = game.observe(Viewer::P1).unwrap();
        let field = observation.players[0]
            .zones
            .iter()
            .find(|zone| zone.kind == ObservedZone::Field)
            .unwrap();
        let state = field.cards[0].card.properties.state.as_ref().unwrap();
        assert_eq!(state.quotas.as_deref(), Some([].as_slice()));
    }
}
