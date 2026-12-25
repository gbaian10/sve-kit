#![expect(
    clippy::indexing_slicing,
    reason = "Validated JSON uses total read indexing; writes target constructed objects."
)]
use super::turn_state::{
    Battle, EndStage, EndingRule, Flow, GameOutcome, SavedField, StartCheck, TurnPhase,
};
use crate::game::object_state::{Flag, ObjectNumber};
use crate::game::rule_event::{EventCause, RuleEvent};
use crate::ir::Phase;
use crate::ir::{ELEMENTAL_TRAITS, trait_matches};
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use core::mem::take;
use serde_json::{Value, json};

use super::{Frame, Game, Seat, Step, list, other, string};
use crate::ir::SnapshotId;
use crate::{EngineFailure, Result, invalid};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RuleStop {
    Opening,
    Main,
    Quick,
    Closing,
}

impl RuleStop {
    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::Opening => "pregame",
            Self::Main => "main",
            Self::Quick => "quick",
            Self::Closing => "end",
        }
    }
}

impl Game {
    pub(in crate::game) fn apply_rule_decision(
        &mut self,
        decision: &Value,
        node: &str,
    ) -> Result<Step> {
        if !decision.is_object() {
            return Err(invalid("decision must be an object"));
        }
        let before = self.clone();
        let layered = self.internal_numeric_active();
        self.node = node.into();
        self.emitted.clear();
        let point = self.input_point();
        let mut request = decision.clone();
        if request.get("by").is_none() {
            request["by"] = json!(point.map(|(seat, _)| seat));
        }
        if request.get("at").is_none() {
            request["at"] = json!(point.map(|(_, stop)| stop.name()));
        }
        match self.decide_inner(&request).and_then(|outcome| {
            // Grants or new objects could add triggers whose waits typed layers cannot order yet;
            // the last layer may expire within this input after such a wait already happened.
            if layered || self.internal_numeric_active() {
                self.check_internal_fixture()?;
            }
            Ok(outcome)
        }) {
            Ok(outcome) => Ok(Step {
                outcome,
                events: take(&mut self.emitted),
            }),
            Err(error) => {
                let high = self.state.ir_epoch.value();
                *self = before;
                self.raise_ir_epoch(high);
                Err(error)
            }
        }
    }

    fn decide_inner(&mut self, decision: &Value) -> Result<String> {
        let before = self.state.clone();
        let operation = string(&decision["do"]);
        let Some((seat, stop)) = self.input_point() else {
            return Ok("game-end".into());
        };
        let by = decision["by"].as_str().unwrap_or(seat);
        let at = decision["at"].as_str().unwrap_or_else(|| stop.name());
        if by != seat || at != stop.name() {
            return Ok(Self::rejection(operation).into());
        }
        let timing_matches = match stop {
            RuleStop::Main => matches!(operation, "evolve" | "attack" | "end-phase"),
            RuleStop::Quick => operation == "pass",
            RuleStop::Opening => matches!(
                operation,
                "choose-start-amulet" | "choose-first" | "mulligan"
            ),
            RuleStop::Closing => matches!(operation, "guard-act" | "end-discard"),
        };
        if !timing_matches {
            return Ok(Self::rejection(operation).into());
        }
        let accepted = match operation {
            "choose-start-amulet" | "choose-first" | "mulligan" => {
                self.opening_decision(decision)?
            }
            "evolve" => self.evolve_decision(decision)?,
            "attack" => self.attack(decision)?,
            "end-phase" => {
                if self.attack_required()? {
                    false
                } else {
                    self.start_end()?;
                    true
                }
            }
            "guard-act" => self.guard_act(decision)?,
            "end-discard" => self.end_discard(decision)?,
            "pass" => {
                self.pass()?;
                true
            }
            _ => {
                return Err(EngineFailure::Unsupported(format!(
                    "decision operation: {operation}"
                )));
            }
        };
        if !accepted {
            self.state = before;
            self.emitted.clear();
            return Ok(Self::rejection(operation).into());
        }
        // Battle checks require all simultaneous hits to finish ordering and commit.
        if self.typed.is_none() {
            self.checks()?;
        }
        Ok(if self.state.game.is_some() {
            "game-end"
        } else {
            "resolved"
        }
        .into())
    }

    fn rejection(operation: &str) -> &'static str {
        match operation {
            "attack" => "cannot-attack",
            "evolve" => "cannot-evolve",
            _ => "cannot-play",
        }
    }

    pub(super) fn input_point(&self) -> Option<(&'static str, RuleStop)> {
        if self.state.game.is_some() {
            return None;
        }
        Some(match &self.state.flow {
            Flow::Pregame(opening) => (
                self.opening_actor(opening).map_or("", Seat::name),
                RuleStop::Opening,
            ),
            Flow::Battle(_)
            | Flow::End {
                stage: EndStage::Triggers | EndStage::Quick,
            } => (other(self.active()), RuleStop::Quick),
            Flow::End {
                stage: EndStage::Guard | EndStage::Discard,
            } => (self.active(), RuleStop::Closing),
            Flow::Main { .. } => (self.active(), RuleStop::Main),
        })
    }

    pub(super) fn start_frame(
        &self,
        source: &str,
        reference: Value,
        decision: &Value,
    ) -> Result<Frame> {
        let mut frame = self.frame_for(source)?;
        frame.reference = reference;
        frame.decision = decision.clone();
        frame.cause = EventCause::Decision(Arc::clone(&self.node));
        Ok(frame)
    }

    fn evolve_decision(&mut self, decision: &Value) -> Result<bool> {
        let source = self.object(string(&decision["source"]))?;
        self.require_internal_abilities(&source.id, "evolution")?;
        self.internal_evolve_action(decision)
    }

    fn attack(&mut self, decision: &Value) -> Result<bool> {
        let id = string(&decision["attacker"]);
        let target = string(&decision["target"]);
        self.apply_attack(id, target, Some(decision))
    }

    pub(in crate::game) fn apply_attack(
        &mut self,
        id: &str,
        target: &str,
        original: Option<&Value>,
    ) -> Result<bool> {
        // Preserve the attack's declaration in the referee flow.
        let request =
            json!({"do":"attack","attacker":id,"target":target,"by":self.active(),"at":"main"});
        let decision = original.unwrap_or(&request);
        if !self.can_attack(id, target)? {
            return Ok(false);
        }
        let before = SnapshotId(self.state.ir_epoch.value());
        let cause = EventCause::Decision(Arc::clone(&self.node));
        self.change_posture(&[id.into()], true, &cause)?;
        self.bump(&format!("{}.attacks", self.active()), 1);
        self.bump(&format!("{id}.attacks"), 1);
        let attacks = self
            .object(id)?
            .state
            .number_or_zero(ObjectNumber::AttacksThisTurn);
        self.object_mut(id)?
            .state
            .set_number(ObjectNumber::AttacksThisTurn, attacks.saturating_add(1));
        let traits = self.card_traits(id)?.into_owned();
        let elemental_references = ELEMENTAL_TRAITS.into_iter().filter(|attribute| {
            !traits.contains(*attribute)
                && traits.iter().any(|actual| trait_matches(actual, attribute))
        });
        for trait_name in traits
            .iter()
            .map(String::as_str)
            .chain(elemental_references)
        {
            self.bump(&format!("{}.trait_attacks.{trait_name}", self.active()), 1);
        }
        let group = self.group();
        let event = self.emit(
            &RuleEvent::Attack {
                attacker: id,
                target,
            },
            &cause,
            group,
        );
        let actor = self.active().to_owned();
        self.player_step_actor(&event, &actor);
        self.state.flow = Flow::Battle(Arc::new(Battle {
            attacker: SavedField::Value(id.into()),
            attacker_generation: SavedField::Value(self.object(id)?.generation),
            cause: SavedField::Value(EventCause::Event(event)),
            decision: SavedField::Value(decision.clone()),
            target: SavedField::Value(target.into()),
            target_generation: SavedField::from_option(if target.ends_with(".leader") {
                None
            } else {
                Some(self.object(target)?.generation)
            }),
            other: BTreeMap::new(),
        }));
        self.require_ability_sources("event attack subscriptions")?;
        self.group();
        self.internal_attack_event(id, target, before)?;
        Ok(true)
    }

    pub(in crate::game) fn attacker_against_leader(&self, defender: &str) -> Result<Option<&str>> {
        let Flow::Battle(battle) = &self.state.flow else {
            return Ok(None);
        };
        if battle.target().strip_suffix(".leader") != Some(defender) {
            return Ok(None);
        }
        let attacker = battle.attacker();
        let current = self.object(attacker)?;
        if current.zone != "field"
            || battle.attacker_generation.value() != Some(&current.generation)
            || current.controller == defender
            || !self.object_type(attacker)?.contains("フォロワー")
        {
            return Ok(None);
        }
        Ok(Some(attacker))
    }

    pub(in crate::game) fn attacking_opposing_leader(&self, attacker: &str) -> Result<bool> {
        let controller = &self.object(attacker)?.controller;
        Ok(self.attacker_against_leader(other(controller))? == Some(attacker))
    }

    pub(in crate::game) fn retarget_leader_attack(
        &mut self,
        defender: &str,
        attacker: &str,
        target: &str,
        generation: Option<u64>,
    ) -> Result<()> {
        if self.attacker_against_leader(defender)? != Some(attacker) || attacker == target {
            return Ok(());
        }
        if let Some(leader) = target.strip_suffix(".leader") {
            if leader == defender || generation.is_some() {
                return Ok(());
            }
            self.player(leader)?;
        } else {
            let object = self.object(target)?;
            if object.zone != "field"
                || Some(object.generation) != generation
                || !self.object_type(target)?.contains("フォロワー")
            {
                return Ok(());
            }
        }
        // The original declaration remains the history and cause of this battle.
        let Flow::Battle(battle) = &mut self.state.flow else {
            return Err(invalid("missing battle while retargeting"));
        };
        let battle = Arc::make_mut(battle);
        battle.target = SavedField::Value(target.into());
        battle.target_generation = SavedField::from_option(generation);
        Ok(())
    }

    fn pass(&mut self) -> Result<()> {
        match &self.state.flow {
            Flow::Battle(battle) => {
                let battle = Arc::clone(battle);
                self.state.flow = Flow::MAIN;
                let source = battle.attacker();
                let target = battle.target();
                let leader_attack = target.ends_with(".leader");
                let attacker = self.object(source)?;
                if attacker.zone != "field"
                    || battle
                        .attacker_generation
                        .value()
                        .is_some_and(|generation| attacker.generation != *generation)
                    || !self.object_type(source)?.contains("フォロワー")
                {
                    return Ok(());
                }
                if !leader_attack {
                    let defender = self.object(target)?;
                    if defender.zone != "field"
                        || battle
                            .target_generation
                            .value()
                            .is_some_and(|generation| defender.generation != *generation)
                        || !self.object_type(target)?.contains("フォロワー")
                    {
                        return Ok(());
                    }
                }
                let mut frame = self.start_frame(
                    source,
                    Value::Null,
                    battle.decision.value().unwrap_or(&Value::Null),
                )?;
                frame.cause = battle.cause.value().cloned().unwrap_or_default();
                let mut hits = vec![
                    json!({"source":source,"source_generation":self.object(source)?.generation,"target":target,"amount":self.internal_combat_damage(source)?,"battle":true,"attack":true}),
                ];
                if !leader_attack {
                    hits.push(json!({"source":target,"source_generation":self.object(target)?.generation,"target":source,"amount":self.internal_combat_damage(target)?,"battle":true}));
                    if self.keywords(source)?.contains("bane") {
                        self.object_mut(target)?
                            .state
                            .set_flag(Flag::BaneDamaged, true);
                    }
                    if self.keywords(target)?.contains("bane") {
                        self.object_mut(source)?
                            .state
                            .set_flag(Flag::BaneDamaged, true);
                    }
                }
                self.internal_battle_damage(frame, hits)?;
            }
            Flow::End { .. } => {
                self.state.flow = Flow::End {
                    stage: EndStage::Discard,
                }
            }
            Flow::Main { .. } | Flow::Pregame(_) => return Err(invalid("pass outside Quick")),
        }
        Ok(())
    }

    /// Opening and turn start share this entry so Main Begin fires exactly once per turn.
    pub(super) fn start_main(&mut self) -> Result<()> {
        self.state.turn.set_phase(TurnPhase::Main);
        self.record_player_phase();
        self.state.flow = Flow::MAIN;
        self.internal_phase_event(Phase::Main, SnapshotId(self.state.ir_epoch.value()))?;
        self.require_ability_sources("event main_start subscriptions")?;
        self.group();
        Ok(())
    }

    pub(in crate::game) fn start_end(&mut self) -> Result<()> {
        let before = SnapshotId(self.state.ir_epoch.value());
        self.state.turn.set_phase(TurnPhase::End);
        self.record_player_phase();
        self.state.flow = Flow::End {
            stage: EndStage::Triggers,
        };
        self.require_ability_sources("event end subscriptions")?;
        // Preserve the coordinates of the end-phase and delayed-event batches in the referee trace.
        self.group();
        self.group();
        self.internal_phase_event(Phase::End, before)?;
        Ok(())
    }
    fn guard_act(&mut self, decision: &Value) -> Result<bool> {
        if self.state.flow
            != (Flow::End {
                stage: EndStage::Guard,
            })
            || !self
                .end_choices(self.active())?
                .iter()
                .any(|choice| super::legal::unordered_selection_matches(choice, decision))
        {
            return Ok(false);
        }
        let selected = list(&decision["select"])
            .iter()
            .map(|id| string(id).to_owned())
            .collect::<Vec<_>>();
        for id in &selected {
            if self.object(id)?.controller != self.active() || !self.keywords(id)?.contains("guard")
            {
                return Ok(false);
            }
        }
        self.apply_end_guard(&selected)?;
        Ok(true)
    }

    pub(in crate::game) fn apply_end_guard(&mut self, selected: &[String]) -> Result<()> {
        self.change_posture(
            selected,
            true,
            &EventCause::Decision(Arc::clone(&self.node)),
        )?;
        self.state.flow = Flow::End {
            stage: EndStage::Quick,
        };
        Ok(())
    }

    fn end_discard(&mut self, decision: &Value) -> Result<bool> {
        if self.state.flow
            != (Flow::End {
                stage: EndStage::Discard,
            })
            || !self
                .end_choices(self.active())?
                .iter()
                .any(|choice| super::legal::unordered_selection_matches(choice, decision))
        {
            return Ok(false);
        }
        let selected = list(&decision["select"])
            .iter()
            .map(|id| string(id).to_owned())
            .collect::<Vec<_>>();
        self.apply_end_discard(&selected)?;
        Ok(true)
    }

    pub(in crate::game) fn apply_end_discard(&mut self, selected: &[String]) -> Result<()> {
        let frame = Frame {
            controller: self.active().into(),
            cause: EventCause::rule("7.4.7"),
            ..Frame::default()
        };
        let pending = self.internal_prepare_rule_discard(selected, &frame)?;
        self.discard(selected, &frame)?;
        self.internal_commit_rule_discard(pending)?;
        Ok(())
    }

    pub(in crate::game) fn hand_excess(&self, seat: &str) -> Result<u64> {
        if self.player(seat)?.unlimited_hand {
            return Ok(0);
        }
        u64::try_from(self.zone_count(seat, "hand").saturating_sub(7).max(0)).map_err(invalid)
    }

    fn next_turn(&mut self) -> Result<()> {
        let turn = self.state.schedule.close()?;
        self.internal_numeric_end_turn(turn)?;
        self.internal_keywords_end_turn(turn);
        self.internal_suppressions_end_turn(turn);
        self.internal_drive_end_turn(turn);
        self.internal_attack_restrictions_end_turn(turn);
        self.internal_ability_restrictions_end_turn(turn);
        self.internal_delayed_end_turn(turn);
        self.internal_player_play_end_turn(turn);
        self.internal_preventions_end_turn(turn);
        self.internal_phase_restrictions_end_turn();
        self.internal_expire_fanfare_multiplier()?;
        let active = self.next_scheduled_player()?;
        let seat = active.name();
        self.state.turn.set_active(active);
        self.state.schedule.begin()?;
        self.internal_numeric_begin_turn()?;
        self.internal_keywords_begin_turn()?;
        self.internal_suppressions_begin_turn()?;
        self.internal_preventions_begin_turn()?;
        self.internal_player_cost_begin_turn()?;
        self.internal_attack_restrictions_begin_turn()?;
        self.player_mut(seat)?.defense_protected = false;
        self.state.turn.set_phase(TurnPhase::Start);
        self.state.flow = Flow::MAIN;
        let elapsed = self.state.turn.signed_elapsed(seat).saturating_add(1);
        self.state
            .turn
            .set_elapsed(active, u64::try_from(elapsed).map_err(invalid)?);
        self.record_player_turn_started();
        self.record_player_phase();
        self.internal_reset_turn_counters_and_facts();
        self.internal_reset_object_turn_marks();
        let prevent_gain = self.restricted(&format!("{seat}.leader"), "normal_max_pp_gain")?;
        let prevent_draw = self.restricted(&format!("{seat}.leader"), "normal_draw")?;
        let player = self.player_mut(seat)?;
        let (before_max, before) = (
            player.pp.maximum().unwrap_or_default(),
            player.pp.current().unwrap_or_default(),
        );
        let max = before_max.saturating_add(i64::from(!prevent_gain)).min(10);
        player.pp = super::Pp::new(max, max);
        self.record_player_resource(
            seat,
            "maximum_pp",
            before_max,
            max,
            &EventCause::rule("7.2.1"),
        );
        self.record_player_resource(seat, "pp", before, max, &EventCause::rule("7.2.2"));
        let mut standing = Vec::new();
        for id in self.zone_ids(seat, "field") {
            if !self.restricted(id, "normal_stand")? && !self.internal_rule_stand_blocked(id)? {
                standing.push(id.to_owned());
            }
        }
        // "このターン中に場に出た" covers both fields, so every new turn clears both.
        for id in self.field_ids() {
            self.object_mut(&id)?
                .state
                .set_flag(Flag::EnteredThisTurn, false);
        }
        self.change_posture(&standing, false, &EventCause::rule("7.2.3"))?;
        self.internal_finish_rule_stand()?;
        let frame = Frame {
            controller: seat.into(),
            cause: EventCause::rule("7.2.4"),
            ..Frame::default()
        };
        if !prevent_draw
            && let Some(drawn) =
                self.draw(seat, &frame, super::player::events::MovementMethod::Draw)?
        {
            self.internal_rule_draw_event(seat, &drawn)?;
        }
        // Start checks can leave typed occurrences that must finish before Main begins.
        self.state.flow = Flow::Main {
            stage: Some(StartCheck::StartCheck),
        };
        self.checks()
    }

    pub(super) fn win_for_players(&mut self, players: Vec<String>, frame: &Frame) -> Result<()> {
        let mut winners = Vec::new();
        for seat in players {
            if !self.restricted(&format!("{seat}.leader"), "win")? {
                winners.push(seat);
            }
        }
        if !winners.is_empty() {
            self.state.game = Some(GameOutcome {
                winner: match winners.as_slice() {
                    [winner] => Seat::parse(winner),
                    _ => None,
                },
                rule: EndingRule::Effect,
            });
            let group = self.group();
            // Players made to win together are one result: no single one of them won.
            let player_batch = self.player_event_mark();
            for seat in winners {
                self.emit(
                    &RuleEvent::Result {
                        player: &seat,
                        won: true,
                        ability: Some(&frame.reference),
                    },
                    &frame.cause,
                    group,
                );
            }
            self.seal_player_event_batch(player_batch);
        }
        Ok(())
    }

    pub(super) fn lose_for_players(&mut self, players: Vec<String>, frame: &Frame) -> Result<()> {
        let mut losers = Vec::new();
        for seat in players {
            if !self.restricted(&format!("{seat}.leader"), "lose")? {
                losers.push(seat);
            }
        }
        if losers.is_empty() {
            return Ok(());
        }
        // In a two-seat game, a single loss immediately gives the other seat the win.
        let winner = match losers.as_slice() {
            [loser] => Seat::parse(loser).map(Seat::opponent),
            _ => None,
        };
        self.state.game = Some(GameOutcome {
            winner,
            rule: EndingRule::Effect,
        });
        let group = self.group();
        let player_batch = self.player_event_mark();
        for loser in losers {
            self.emit(
                &RuleEvent::Result {
                    player: &loser,
                    won: false,
                    ability: Some(&frame.reference),
                },
                &frame.cause,
                group,
            );
        }
        self.seal_player_event_batch(player_batch);
        Ok(())
    }

    pub(super) fn checks(&mut self) -> Result<()> {
        if self.state.game.is_some() {
            self.internal_terminal_cleanup();
            return Ok(());
        }
        let mut losers = Vec::new();
        for (seat, forbidden) in Seat::ALL.into_iter().zip(self.loss_restrictions()?) {
            if forbidden {
                continue;
            }
            let player = self.state.players.get(seat);
            if player.leader.life().unwrap_or_default() <= 0 {
                losers.push((seat, EndingRule::Life));
                continue;
            }
            if self.state.draws_failed.contains(seat.name()) {
                losers.push((seat, EndingRule::DrawFailure));
            }
        }
        if !self.state.draws_failed.is_empty() {
            self.state.draws_failed.clear();
        }
        if !losers.is_empty() {
            self.state.game = Some(match losers.as_slice() {
                [(seat, rule)] => GameOutcome {
                    winner: Some(seat.opponent()),
                    rule: *rule,
                },
                _ => GameOutcome {
                    winner: None,
                    rule: EndingRule::SimultaneousDefeat,
                },
            });
            let group = self.group();
            // Players defeated at the same check lose together: neither result alone says
            // that the other player did not win.
            let player_batch = self.player_event_mark();
            for (seat, rule) in losers {
                let rule = rule.number();
                self.emit(
                    &RuleEvent::Result {
                        player: seat.name(),
                        won: false,
                        ability: None,
                    },
                    &EventCause::rule(rule),
                    group,
                );
            }
            self.seal_player_event_batch(player_batch);
            self.internal_terminal_cleanup();
            return Ok(());
        }
        if self.clean_attachment_rules()? || self.clean_field_rules()? {
            return self.checks();
        }
        if !self.card_runtime.has_pending()
            && matches!(
                self.state.flow,
                Flow::Main {
                    stage: Some(StartCheck::StartCheck)
                }
            )
        {
            self.start_main()?;
        }
        if !self.card_runtime.has_pending()
            && self.state.flow
                == (Flow::End {
                    stage: EndStage::Triggers,
                })
        {
            let mut guards = false;
            for id in self.zone_ids(self.active(), "field") {
                if !self.object(id)?.state.is(Flag::Acted) && self.keywords(id)?.contains("guard") {
                    guards = true;
                    break;
                }
            }
            self.state.flow = Flow::End {
                stage: if guards {
                    EndStage::Guard
                } else {
                    EndStage::Quick
                },
            };
        }
        if !self.card_runtime.has_pending()
            && self.state.flow
                == (Flow::End {
                    stage: EndStage::Discard,
                })
            && self.hand_excess(self.active())? == 0
        {
            self.next_turn()?;
            return self.checks();
        }
        Ok(())
    }
}
