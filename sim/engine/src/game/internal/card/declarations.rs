//! Menu options use the same declaration and payment stages as live play.

use super::super::grant::EffectiveAbility;
use super::{ActivationKey, CardPlay, Game, PlayerId, Result};
use crate::game::player::observation::{EffectSource, seat};
use crate::game::player::{ActivationOption, Viewer};
use crate::invalid;
use crate::ir::{AbilityKind, AbilityOrigin};

struct ActivationCandidate {
    ability: EffectiveAbility,
    source: Option<EffectSource>,
    line: u64,
}

pub(super) mod probe;

impl Game {
    pub(in crate::game) fn main_card_declaration_available(
        &self,
        holder: &str,
        actor: PlayerId,
    ) -> Result<bool> {
        let slot = self.locate(holder)?;
        let object = self.object(slot)?;
        if !self.is_object_printing_loaded(object) || !self.card_play_permission(slot, actor)? {
            return Ok(false);
        }
        let kind = self.object_type(slot)?;
        let field_card = matches!(
            kind,
            "フォロワー"
                | "アミュレット"
                | "フォロワー・トークン"
                | "アミュレット・トークン"
                | "フォロワー・アドバンス"
        );
        if !field_card {
            if !matches!(kind, "スペル" | "スペル・トークン" | "スペル・アドバンス")
            {
                return Ok(false);
            }
            if kind != "スペル・トークン"
                && self
                    .printed_ability_plans_matching(slot, |ability| {
                        ability.kind == AbilityKind::Spell
                    })?
                    .next()
                    .is_none()
            {
                return Ok(false);
            }
        }
        self.check_card_play_context(holder, actor)?;
        if self.intrinsic_play_unaffordable(slot, kind, actor)? {
            // Tests still run the probe: it must not find the play payable, but may fail on an
            // inconsistent position, which the shortcut reports as unplayable.
            #[cfg(debug_assertions)]
            self.check_unaffordable(holder, actor);
            return Ok(false);
        }
        if self.intrinsic_play_affordable(slot, kind, actor)? {
            // Tests still run the probe, which must find the play payable.
            #[cfg(debug_assertions)]
            self.check_affordable(holder, actor);
            return Ok(true);
        }
        let mut probe = self.declaration_probe();
        let execution = probe.prepare_permitted_card_execution(holder, actor, None);
        probe.declaration_payable(execution)
    }

    #[cfg(debug_assertions)]
    fn check_unaffordable(&self, holder: &str, actor: PlayerId) {
        let mut probe = self.declaration_probe();
        let execution = probe.prepare_permitted_card_execution(holder, actor, None);
        let probed = probe.declaration_payable(execution);
        debug_assert!(
            !matches!(probed, Ok(true)),
            "unaffordable {holder} probed as payable"
        );
    }

    #[cfg(debug_assertions)]
    fn check_affordable(&self, holder: &str, actor: PlayerId) {
        let mut probe = self.declaration_probe();
        let execution = probe.prepare_permitted_card_execution(holder, actor, None);
        let probed = probe.declaration_payable(execution);
        debug_assert!(
            matches!(probed, Ok(true)),
            "affordable {holder} probed as {probed:?}"
        );
    }

    fn main_activation_candidates(
        &self,
        holder: &str,
        actor: Viewer,
    ) -> Result<Vec<ActivationCandidate>> {
        let object = self.object(holder)?;
        if !self.is_object_printing_loaded(object) || object.controller != seat(actor) {
            return Ok(vec![]);
        }
        let mut candidates = Vec::new();
        for ability in self.effective_abilities_matching(holder, |ability| {
            ability.kind == AbilityKind::Activated && !super::evolution::intrinsic(ability)
        })? {
            if !self.activation_holder_available(holder, &ability, actor.player())? {
                continue;
            }
            let line = if let Some(origin) = &ability.grant {
                match &ability.node.source.origin {
                    AbilityOrigin::Printed { line, .. } => line.0,
                    _ => u64::from(origin.provider().span.line),
                }
            } else {
                super::printed_origin(&ability.node.source.origin)?.1.0
            };
            let source = self.activation_text_source(holder, &ability, actor)?;
            candidates.push(ActivationCandidate {
                ability,
                source,
                line,
            });
        }
        candidates.sort_by_key(|candidate| {
            (
                candidate.source.as_ref().map(|source| {
                    (
                        source.card.clone(),
                        source.face,
                        source.line,
                        source.holder.clone(),
                    )
                }),
                candidate.line,
            )
        });
        Ok(candidates)
    }

    pub(in crate::game) fn main_activation_options(
        &self,
        holder: &str,
        actor: Viewer,
        first: bool,
    ) -> Result<Vec<ActivationOption>> {
        let mut options = Vec::new();
        for (ordinal, candidate) in self
            .main_activation_candidates(holder, actor)?
            .into_iter()
            .enumerate()
        {
            if self.activation_cost_unpayable(holder, &candidate.ability, actor.player())? {
                // Tests still run the probe: it must not find the activation payable, but may fail
                // on an inconsistent position, which the shortcut reports as unpayable.
                #[cfg(debug_assertions)]
                self.check_unpayable_activation(holder, &candidate.ability, actor);
                continue;
            }
            let mut probe = self.declaration_probe();
            let source = probe.internal_effective_source(holder, &candidate.ability)?;
            let execution = probe.prepare_effective_activation(
                holder,
                &candidate.ability,
                actor.player(),
                source,
            );
            if probe.declaration_payable(execution)? {
                options.push(ActivationOption {
                    ordinal: u64::try_from(ordinal).map_err(invalid)?,
                    source: candidate.source,
                    line: candidate.line,
                });
                if first {
                    break;
                }
            }
        }
        Ok(options)
    }

    #[cfg(debug_assertions)]
    fn check_unpayable_activation(&self, holder: &str, ability: &EffectiveAbility, actor: Viewer) {
        let mut probe = self.declaration_probe();
        let probed = probe
            .internal_effective_source(holder, ability)
            .and_then(|source| {
                let execution =
                    probe.prepare_effective_activation(holder, ability, actor.player(), source);
                probe.declaration_payable(execution)
            });
        debug_assert!(
            !matches!(probed, Ok(true)),
            "unpayable activation of {holder} probed as payable"
        );
    }

    pub(in crate::game) fn activate_main_option(
        &mut self,
        holder: &str,
        ordinal: u64,
        actor: Viewer,
        declared: &mut bool,
    ) -> Result<CardPlay> {
        let selected = self
            .main_activation_candidates(holder, actor)?
            .into_iter()
            .nth(usize::try_from(ordinal).map_err(invalid)?)
            .ok_or_else(|| invalid("retired main activation option"))?;
        self.activate_internal_entry(
            holder,
            &ActivationKey::Effective {
                definition: selected.ability.node.id,
                grant: selected.ability.grant.map(Box::new),
            },
            actor.player(),
            declared,
        )
    }
}

#[cfg(all(test, feature = "runner"))]
mod tests {
    use super::{Game, PlayerId, Result};
    use crate::game::player::{Input, MainIntentKind, QuestionShape, Viewer};
    use crate::game::repository;
    use serde_json::{Value, json};

    fn position(hand: &str, ex: &str, pp: u8, field: &[&str]) -> Result<Game> {
        let field: Vec<_> = field
            .iter()
            .enumerate()
            .map(|(slot, card)| json!({"id":format!("field-{slot}"),"card":card}))
            .collect();
        Game::from_selected_effects(
            repository::selection().clone(),
            &json!({
                "history":"explicit",
                "turn":{"active":"P1","first_player":"P1","phase":"main","elapsed_turns":{"P1":4_u8,"P2":3_u8}},
                "players":{
                    "P1":{"leader":{"life":20_u8},"pp":{"current":pp,"max":5_u8},
                        "zones":{"hand":[{"id":"hand","card":hand}],"ex":[{"id":"ex","card":ex}],"field":field}},
                    "P2":{"leader":{"life":20_u8},"pp":{"current":0_u8,"max":5_u8}}
                }
            }),
            &Value::Null,
            &Value::Null,
            "unaffordable-play",
        )
    }

    /// Whether the public main menu offers to play `number`; `None` without a main menu.
    fn menu_offers(game: &mut Game, number: &str) -> Option<bool> {
        game.advance_player_input();
        let Input::Question(question) = game.input(Viewer::P1) else {
            return None;
        };
        let QuestionShape::ActionWindow(actions) = question.shape else {
            return None;
        };
        Some(actions.intents.iter().any(
            |intent| matches!(&intent.kind, MainIntentKind::Play { card } if card.properties.card == number),
        ))
    }

    // The public menu cannot show whether the probe ran, so the helper is asserted directly.
    #[test]
    fn unaffordable_intrinsic_play_skips_only_the_probes_it_proves() {
        let actor = PlayerId { seat: 1 };
        // The EX zone always holds a cost-2 Golem token.
        // (hand card, PP, field, holder, skips the probe, menu offers it)
        for (hand, pp, field, holder, skipped, offered) in [
            ("BP01-171", 0, &[][..], "hand", true, false),
            ("BP01-171", 1, &[][..], "hand", false, true),
            ("BP01-171", 1, &[][..], "ex", true, false),
            // The field's static cost reduction makes the Golem token affordable.
            ("BP01-171", 1, &["BP01-055"][..], "ex", false, true),
            // The card's own cost modifiers are left to the probe.
            ("BP01-104", 0, &[][..], "hand", false, false),
            // A Spell pays its printed cost first, quoted like a field card's.
            ("BP01-056", 3, &[][..], "hand", true, false),
            ("BP01-056", 4, &[][..], "hand", false, true),
        ] {
            let mut game = position(hand, "BP01-T09", pp, field).unwrap();
            let slot = game.locate(holder).unwrap();
            let kind = game.object_type(slot).unwrap();
            assert_eq!(
                game.intrinsic_play_unaffordable(slot, kind, actor).unwrap(),
                skipped,
                "{hand} at {holder} with {pp} PP and {field:?}"
            );
            let number = if holder == "ex" { "BP01-T09" } else { hand };
            assert_eq!(
                menu_offers(&mut game, number),
                Some(offered),
                "{hand} at {holder} with {pp} PP and {field:?}"
            );
        }
    }

    #[test]
    fn affordable_intrinsic_play_skips_only_the_probes_it_proves() {
        let actor = PlayerId { seat: 1 };
        let four = ["BP01-171"; 4];
        let five = ["BP01-171"; 5];
        let golem = "BP01-T09";
        // (hand card, EX card, PP, field, holder, skips the probe, menu offers it)
        for (hand, ex, pp, field, holder, skipped, offered) in [
            ("BP01-171", golem, 1, &[][..], "hand", true, true),
            ("BP01-171", golem, 3, &[][..], "hand", true, true),
            ("BP01-171", golem, 0, &[][..], "hand", false, false),
            ("BP01-171", golem, 1, &four[..], "hand", true, true),
            ("BP01-171", golem, 1, &five[..], "hand", false, false),
            // Any input that can change the quote, here a field cost declaration, is left to
            // the probe even where the printed cost is covered.
            ("BP01-171", golem, 1, &["BP01-055"][..], "hand", false, true),
            // Spells, EX cards and tokens are left to the probe.
            ("BP01-056", golem, 4, &[][..], "hand", false, true),
            ("BP01-056", "BP01-171", 1, &[][..], "ex", false, true),
            ("BP01-171", golem, 2, &[][..], "ex", false, true),
            // An amulet in hand is covered like a follower.
            ("BP01-016", golem, 5, &[][..], "hand", true, true),
        ] {
            let mut game = position(hand, ex, pp, field).unwrap();
            let slot = game.locate(holder).unwrap();
            let kind = game.object_type(slot).unwrap();
            assert_eq!(
                game.intrinsic_play_affordable(slot, kind, actor).unwrap(),
                skipped,
                "{hand} or {ex} at {holder} with {pp} PP and {field:?}"
            );
            let number = if holder == "ex" { ex } else { hand };
            assert_eq!(
                menu_offers(&mut game, number),
                Some(offered),
                "{hand} or {ex} at {holder} with {pp} PP and {field:?}"
            );
        }
    }
}
