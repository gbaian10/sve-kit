use crate::game::object_state::Flag;
use crate::game::rules::RuleStop;
use crate::game::turn_state::{EndStage, Flow};
use alloc::collections::BTreeSet;
use alloc::sync::Arc;
use serde_json::{Value, json};

use super::{Game, list, other};
use crate::ir::EffectDefinitionId;
use crate::{Result, invalid};

pub(super) struct AttackCheck<'game> {
    game: &'game Game,
    attacker: &'game str,
    controller: &'game str,
    keywords: Arc<BTreeSet<String>>,
    restricted: Option<bool>,
    can_attack_when_new: bool,
    can_attack_leader_when_new: bool,
    guards: Option<Vec<&'game str>>,
}

impl<'game> AttackCheck<'game> {
    fn guards(&self) -> Result<Vec<&'game str>> {
        if self.game.restricted(self.attacker, "ignore_guard")? {
            return Ok(vec![]);
        }
        let mut guards = Vec::new();
        for slot in self.game.zone_slots(other(self.controller), "field") {
            let slot = slot?;
            if self.game.object(slot)?.state.is(Flag::Acted)
                && self.game.object_type(slot)?.contains("フォロワー")
            {
                let keywords = self.game.keywords(slot)?;
                if keywords.contains("guard") && !keywords.contains("intimidate") {
                    guards.push(self.game.slot_id(slot)?);
                }
            }
        }
        Ok(guards)
    }

    pub(super) fn allows(
        &mut self,
        target: &str,
        ignored: Option<(&str, EffectDefinitionId)>,
    ) -> Result<bool> {
        let game = self.game;
        if game.internal_attack_restricted(self.attacker, target, ignored)? {
            return Ok(false);
        }
        let restricted = match self.restricted {
            Some(restricted) => restricted,
            None => *self
                .restricted
                .insert(game.restricted(self.attacker, "attack")?),
        };
        if restricted {
            return Ok(false);
        }
        if let Some(seat) = target.strip_suffix(".leader") {
            if game.restricted(self.attacker, "attack_leader")?
                || game.internal_leader_attack_locked(self.attacker)?
                || !self.can_attack_leader_when_new
                || seat != other(self.controller)
            {
                return Ok(false);
            }
        } else {
            if !self.can_attack_when_new {
                return Ok(false);
            }
            let slot = game.locate(target)?;
            let object = game.object(slot)?;
            if object.controller == self.controller
                || object.zone != "field"
                || !game.object_type(slot)?.contains("フォロワー")
                || game.keywords(slot)?.contains("intimidate")
                || (!object.state.is(Flag::Acted) && !self.keywords.contains("assail"))
            {
                return Ok(false);
            }
        }
        let guards = match &self.guards {
            Some(guards) => guards,
            None => self.guards.insert(self.guards()?),
        };
        Ok(guards.is_empty() || guards.contains(&target))
    }
}

pub(super) fn subsets(items: &[String], min: usize, max: usize) -> Vec<Vec<String>> {
    fn visit(
        items: &[String],
        at: usize,
        min: usize,
        max: usize,
        chosen: &mut Vec<String>,
        out: &mut Vec<Vec<String>>,
    ) {
        if chosen.len() >= min {
            out.push(chosen.clone());
        }
        if chosen.len() >= max {
            return;
        }
        for (i, item) in items.iter().enumerate().skip(at) {
            chosen.push(item.clone());
            visit(items, i.saturating_add(1), min, max, chosen, out);
            chosen.pop();
        }
    }
    let mut out = Vec::new();
    visit(items, 0, min, max, &mut Vec::new(), &mut out);
    out
}

pub(super) fn permutations<T>(items: &[T]) -> Vec<Vec<T>>
where
    T: Clone,
{
    if items.is_empty() {
        return vec![Vec::new()];
    }
    let mut out = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let rest = items
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .map(|(_, v)| v.clone())
            .collect::<Vec<_>>();
        for mut tail in permutations(&rest) {
            tail.insert(0, item.clone());
            out.push(tail);
        }
    }
    out
}

pub(super) fn unordered_selection_matches(candidate: &Value, decision: &Value) -> bool {
    let Some(selected) = decision["select"].as_array() else {
        return false;
    };
    let mut actual = selected.iter().map(Value::to_string).collect::<Vec<_>>();
    let mut expected = list(&candidate["select"])
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>();
    actual.sort_unstable();
    expected.sort_unstable();
    candidate["do"] == decision["do"] && actual == expected
}

impl Game {
    pub(super) fn end_choices(&self, seat: &str) -> Result<Vec<Value>> {
        if self.state.flow
            == (Flow::End {
                stage: EndStage::Discard,
            })
        {
            let excess = usize::try_from(self.hand_excess(seat)?).map_err(invalid)?;
            return Ok(subsets(&self.zone_ids_owned(seat, "hand"), excess, excess)
                .into_iter()
                .map(|select| json!({"do":"end-discard","select":select}))
                .collect());
        }
        let mut ids = Vec::new();
        for id in self.zone_ids(seat, "field") {
            if !self.object(id)?.state.is(Flag::Acted) && self.keywords(id)?.contains("guard") {
                ids.push(id.to_owned());
            }
        }
        Ok(subsets(&ids, 0, ids.len())
            .into_iter()
            .map(|select| json!({"do":"guard-act","select":select}))
            .collect())
    }

    pub(crate) fn legal_actions(&self) -> Result<Vec<Value>> {
        if !self.card_runtime.is_empty() {
            self.check_internal_resources()?;
        }
        if self.typed.is_some()
            || self.card_runtime.control.checkpoint.is_some()
            || self.card_runtime.requires_typed_play()
            || self.card_runtime.has_pending()
            || self.state.game.is_some()
            || (!self.card_runtime.is_empty()
                && self
                    .input_point()
                    .is_some_and(|(_, stop)| stop == RuleStop::Quick))
        {
            return Ok(Vec::new());
        }
        let Some((seat, stop)) = self.input_point() else {
            return Ok(Vec::new());
        };
        match stop {
            RuleStop::Opening => self.opening_choices(),
            RuleStop::Closing => self.end_choices(seat),
            RuleStop::Quick => Ok(vec![json!({"do":"pass"})]),
            RuleStop::Main => {
                let mut actions = Vec::new();
                if !self.attack_required()? {
                    actions.push(json!({"do":"end-phase"}));
                }
                let mut targets = vec![format!("{}.leader", other(seat))];
                targets.extend(self.zone_ids(other(seat), "field").map(str::to_owned));
                for attacker in self.zone_ids(seat, "field") {
                    for target in &targets {
                        if self.can_attack(attacker, target)? {
                            actions
                                .push(json!({"do":"attack","attacker":attacker,"target":target}));
                        }
                    }
                }
                Ok(actions)
            }
        }
    }

    pub(super) fn can_attack(&self, id: &str, target: &str) -> Result<bool> {
        self.can_attack_ignoring(id, target, None)
    }

    pub(super) fn can_attack_ignoring(
        &self,
        id: &str,
        target: &str,
        ignored: Option<(&str, EffectDefinitionId)>,
    ) -> Result<bool> {
        self.attack_check(id)?
            .map_or(Ok(false), |mut check| check.allows(target, ignored))
    }

    pub(super) fn attack_check<'game>(
        &'game self,
        id: &'game str,
    ) -> Result<Option<AttackCheck<'game>>> {
        let slot = self.locate(id)?;
        if !self.card_runtime.is_empty() {
            self.require_internal_abilities(slot, "attack")?;
        }
        let object = self.object(slot)?;
        let seat = &object.controller;
        if object.zone != "field"
            || object.state.is(Flag::Acted)
            || seat != self.active()
            || !self.object_type(slot)?.contains("フォロワー")
        {
            return Ok(None);
        }
        let keywords = self.keywords(slot)?;
        let control_changed = object.state.is(Flag::ControlChangedThisTurn);
        let needs_entry_permission = object.state.is(Flag::EnteredThisTurn) || control_changed;
        let evolution_allows_attack = object.state.is(Flag::Evolved)
            && (!control_changed || object.state.is(Flag::EvolvedAfterControlChange));
        let can_attack_leader_when_new = !needs_entry_permission || keywords.contains("storm");
        let can_attack_when_new =
            can_attack_leader_when_new || keywords.contains("rush") || evolution_allows_attack;
        Ok(Some(AttackCheck {
            game: self,
            attacker: id,
            controller: seat,
            keywords,
            restricted: None,
            can_attack_when_new,
            can_attack_leader_when_new,
            guards: None,
        }))
    }

    pub(super) fn targetable_by(&self, id: &str, controller: &str) -> Result<bool> {
        if let Some(slot) = self.state.objects.slot(id)
            && let Some(object) = self.state.objects.at(slot)
            && object.controller != controller
            && object.zone == "field"
        {
            return self
                .keywords(slot)
                .map(|keywords| !keywords.contains("aura"));
        }
        Ok(true)
    }
}
