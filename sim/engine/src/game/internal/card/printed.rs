//! Effective printed definitions are resolved once at the catalogue boundary.
use super::{Game, Result, invalid, player_id, printed_origin};
use crate::EngineFailure;
use crate::catalog::PrintingSlot;
use crate::game::Object;
use crate::game::limit_break::TREASURE;
use crate::game::object_state::Flag;
use crate::ir::names;
use crate::ir::{
    AbilityQualification, AssociationId, CardKind, CardName, Characteristics, ClassId,
    EvolutionState, Generation, Info, Int, KeywordId, ObjectRef, RuntimeAbilityReference, Stat,
    TitleId, TraitId,
};
use serde_json::Value;

fn text(value: &Value) -> Result<&str> {
    value
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| invalid("missing characteristic text"))
}

fn unavailable(
    card: &str,
    face: usize,
    holder: &str,
    generation: u64,
    query: &str,
) -> EngineFailure {
    super::unsupported(&format!(
        "unloaded whole card {card}/{face}, holder {holder} generation {generation}, query {query}: current ability definitions unavailable"
    ))
}

impl Game {
    pub(in crate::game::internal) fn internal_ub_enabled(&self, holder: &str) -> Result<bool> {
        let player = self.player(&self.object(holder)?.controller)?;
        Ok(player.construction == "title"
            && self
                .catalog
                .rule_bindings
                .capability(&player.title_code, "ub_enabled"))
    }
    pub(in crate::game) fn require_internal_abilities(
        &self,
        holder: &str,
        query: &str,
    ) -> Result<()> {
        self.require_object_abilities(self.object(holder)?, query)
    }

    pub(in crate::game) fn require_object_abilities(
        &self,
        object: &Object,
        query: &str,
    ) -> Result<()> {
        // Every admitted print has a validated base face.
        if object.copied_characteristics.is_none()
            && object.state.evolved_with().is_none()
            && object.state.is_front()
            && self.is_object_printing_loaded(object)
        {
            return Ok(());
        }
        let (card, face, slot) = self.effective_print(object)?;
        if self.card_runtime.is_loaded(slot) {
            return Ok(());
        }
        let printed = object.state.evolved_with().unwrap_or(&object.id);
        // A reverse face is selected before reveal while the resource is still in the deck.
        // Resting-face validation belongs to the input boundary, not these availability probes.
        let deck_resource = self
            .card_runtime
            .resources
            .get(printed)
            .is_some_and(|resource| resource == card)
            && self.object(printed)?.zone == "evolve_deck";
        if deck_resource || self.internal_evolution_resource(printed)? {
            return Ok(());
        }
        Err(unavailable(
            card,
            face,
            &object.id,
            object.generation,
            query,
        ))
    }

    pub(in crate::game::internal) fn effective_printing_loaded(
        &self,
        holder: &str,
    ) -> Result<bool> {
        let (_, _, slot) = self.effective_print(self.object(holder)?)?;
        Ok(self.card_runtime.is_loaded(slot))
    }

    pub(in crate::game::internal) fn internal_effective_print(
        &self,
        holder: &str,
    ) -> Result<(String, usize)> {
        let (card, face, _) = self.effective_print(self.object(holder)?)?;
        Ok((card.into(), face))
    }

    fn effective_print<'game>(
        &'game self,
        object: &'game Object,
    ) -> Result<(&'game str, usize, Option<PrintingSlot>)> {
        let effective = if let Some(form) = object.state.evolved_with() {
            let form = self.object(form)?;
            if object.zone != "field"
                || form.zone != "evolution"
                || (form.owner != object.owner
                    && (!object.state.face_matches(&form.state)
                        || !super::evolution::resource_association(self, &object.id, &form.id)?
                        || self
                            .state
                            .objects
                            .values()
                            .filter(|base| base.state.evolved_with() == Some(form.id.as_str()))
                            .count()
                            != 1))
                || !self.object_type(&form.id)?.contains("エボルヴ")
            {
                return Err(invalid("invalid evolution information association"));
            }
            form
        } else {
            object
        };
        let face = effective
            .state
            .face_ordinal()
            .ok_or_else(|| invalid("missing printed face"))?;
        let face = usize::try_from(face).map_err(invalid)?;
        let slot = self.object_printing_slot(effective);
        self.catalog.face_at(slot, &effective.card, face)?;
        if let Some(copied) = &object.copied_characteristics {
            self.catalog.face(&copied.print.card, copied.print.face)?;
            return Ok((
                &copied.print.card,
                copied.print.face,
                self.catalog.printing_slot(&copied.print.card),
            ));
        }
        Ok((&effective.card, face, slot))
    }

    pub(in crate::game::internal) fn internal_printed_abilities(
        &self,
        holder: &str,
    ) -> Result<Vec<super::super::admission::PlannedAbility>> {
        let object = self.object(holder)?;
        if self.treasure_abilities_inactive(holder)? {
            return Ok(Vec::new());
        }
        let field = object.zone == "field";
        let ub_enabled = self.internal_ub_enabled(holder)?;
        Ok(self
            .internal_characteristic_abilities(holder)?
            .into_iter()
            .filter(|ability| {
                (super::printed_keywords::card_declaration(&ability.node).is_none() || field)
                    && (ability.node.qualification != AbilityQualification::UnionBurst
                        || ub_enabled)
            })
            .flat_map(super::super::admission::PlannedAbility::event_alternatives)
            .collect())
    }

    // A card can have a printed keyword while its zone prevents that keyword from acting.
    pub(in crate::game::internal) fn internal_characteristic_abilities(
        &self,
        holder: &str,
    ) -> Result<Vec<super::super::admission::PlannedAbility>> {
        let object = self.object(holder)?;
        if self.card_runtime.is_empty() {
            if !object.state.is(Flag::Silenced) {
                self.internal_effective_print(holder)?;
            }
            return Ok(Vec::new());
        }
        self.require_object_abilities(object, "printed ability set")?;
        let (card, face, slot) = self.effective_print(object)?;
        let Some(program) = slot.and_then(|slot| self.card_runtime.definitions.admitted_card(slot))
        else {
            let printed = self.catalog.face_at(slot, card, face)?;
            if printed["text"].as_str() == Some("")
                && printed["sections"].as_array().is_some_and(Vec::is_empty)
            {
                return Ok(Vec::new());
            }
            return Err(unavailable(
                card,
                face,
                holder,
                object.generation,
                "printed ability set",
            ));
        };
        if object.state.is(Flag::Silenced) || self.internal_suppresses_printed(holder, card, face) {
            return Ok(Vec::new());
        }
        program
            .card()
            .abilities
            .iter()
            .filter(|ability| {
                printed_origin(&ability.node.source.origin).is_ok_and(|(printed, _)| {
                    self.printed_face_ordinal(card, printed)
                        .is_ok_and(|ordinal| ordinal == face)
                })
            })
            .map(|ability| program.ability(ability))
            .collect::<Result<Vec<_>>>()
    }

    pub(in crate::game::internal) fn internal_print_has_keyword(
        &self,
        card: &str,
        face: usize,
        keyword: KeywordId,
    ) -> bool {
        self.card_runtime
            .definitions
            .cards
            .get(card)
            .is_some_and(|program| {
                program.card().abilities.iter().any(|ability| {
                    (super::printed_keywords::card_declaration(&ability.node) == Some(keyword)
                        || super::super::search::has_keyword(&ability.node, keyword))
                        && printed_origin(&ability.node.source.origin).is_ok_and(|(printed, _)| {
                            self.printed_face_ordinal(card, printed)
                                .is_ok_and(|ordinal| ordinal == face)
                        })
                })
            })
            || (keyword == KeywordId::EarthRite
                && self.internal_print_has_earth_rite_exchange(card, face))
    }

    pub(in crate::game::internal) fn internal_print_has_earth_rite_exchange(
        &self,
        card: &str,
        face: usize,
    ) -> bool {
        self.card_runtime
            .definitions
            .cards
            .get(card)
            .is_some_and(|program| {
                program.card().card_play_costs.iter().any(|cost| {
                    cost.node.exchange.as_ref().is_some_and(|exchange| {
                        super::super::search::has_earth_rite_cost(&exchange.node.cost)
                    }) && self
                        .printed_face_ordinal(card, &cost.node.face)
                        .is_ok_and(|printed| printed == face)
                })
            })
    }

    pub(in crate::game) fn internal_printed_name_aliases(
        &self,
        card: &str,
        face: usize,
        field: bool,
    ) -> Result<Vec<String>> {
        let Some(program) = self.card_runtime.definitions.cards.get(card) else {
            let printed = self.catalog.face(card, face)?;
            if printed["text"].as_str() == Some("")
                && printed["sections"].as_array().is_some_and(Vec::is_empty)
            {
                return Ok(Vec::new());
            }
            return Err(super::unsupported(&format!(
                "unloaded whole card {card}/{face}, query complete card names: current ability definitions unavailable"
            )));
        };
        Ok(program
            .card()
            .abilities
            .iter()
            .filter(|ability| {
                printed_origin(&ability.node.source.origin).is_ok_and(|(printed, _)| {
                    self.printed_face_ordinal(card, printed)
                        .is_ok_and(|ordinal| ordinal == face)
                }) && (field || ability.node.active_zones == names::ALL_ZONES)
            })
            .filter_map(|ability| names::name(&ability.node).map(|name| name.0.clone()))
            .collect())
    }

    pub(in crate::game::internal) fn internal_current_reference(
        &mut self,
        holder: &str,
    ) -> Result<ObjectRef> {
        let id = self
            .internal_identities()?
            .into_iter()
            .find(|(_, physical)| physical == holder)
            .map(|(id, _)| id)
            .ok_or_else(|| invalid("missing current object identity"))?;
        Ok(ObjectRef {
            id,
            generation: Generation(self.object(holder)?.generation),
        })
    }

    pub(in crate::game::internal) fn internal_evolution_link(
        &mut self,
        holder: &str,
    ) -> Result<Vec<AssociationId>> {
        let object = self.object(holder)?.clone();
        let Some(form) = object.state.evolved_with() else {
            return Ok(Vec::new());
        };
        self.internal_effective_print(holder)?;
        let source = self.internal_current_reference(holder)?;
        let form = self.internal_current_reference(form)?;
        self.internal_object_association(source, form)
            .map(|link| vec![link])
    }

    pub(in crate::game::internal) fn internal_object_association(
        &mut self,
        source: ObjectRef,
        form: ObjectRef,
    ) -> Result<AssociationId> {
        let next = AssociationId(
            u64::try_from(self.card_runtime.links.len())
                .map_err(invalid)?
                .checked_add(1)
                .ok_or_else(|| invalid("association identities exhausted"))?,
        );
        let link = *self
            .card_runtime
            .links
            .entry((
                source.id.0,
                source.generation.0,
                form.id.0,
                form.generation.0,
            ))
            .or_insert(next);
        Ok(link)
    }

    pub(in crate::game::internal) fn internal_characteristics(
        &mut self,
        holder: &str,
    ) -> Result<Characteristics> {
        let printed_only = self.object(holder)?.zone != "field";
        self.event_characteristics(holder, printed_only)
    }

    pub(in crate::game::internal) fn internal_hand_characteristics(
        &mut self,
        holder: &str,
    ) -> Result<Characteristics> {
        if self.object(holder)?.zone != "hand" {
            return Err(invalid("discard characteristics require a hand card"));
        }
        self.event_characteristics(holder, true)
    }

    fn event_characteristics(
        &mut self,
        holder: &str,
        printed_only: bool,
    ) -> Result<Characteristics> {
        self.require_internal_abilities(holder, "event characteristics and LKI abilities")?;
        let object = self.object(holder)?.clone();
        let (card, face) = self.internal_effective_print(holder)?;
        let printed = self.face(holder)?.clone();
        let kind = match self.object_type(holder)? {
            kind if kind.contains("フォロワー") => CardKind::Follower,
            "スペル" | "スペル・トークン" | "スペル・アドバンス" => {
                CardKind::Spell
            }
            "アミュレット" | "アミュレット・トークン" | "アミュレット・エボルヴ" => {
                CardKind::Amulet
            }
            "クレスト・トークン" => CardKind::Crest,
            TREASURE => CardKind::Treasure,
            _ => return Err(EngineFailure::Unsupported("event card kind".into())),
        };
        let traits = if printed_only {
            printed["traits"]
                .as_array()
                .ok_or_else(|| invalid("unknown printed traits"))?
                .iter()
                .map(|value| text(value).map(|s| TraitId(s.into())))
                .collect::<Result<Vec<_>>>()?
        } else {
            self.card_traits(holder)?.into_iter().map(TraitId).collect()
        };
        let class = Some(ClassId(text(&printed["card_class"])?.into()));
        let title_print = if object.copied_characteristics.is_some() {
            let (physical_card, physical_face) = self.physical_information_print(holder)?;
            self.catalog.face(physical_card, physical_face)?
        } else {
            &printed
        };
        let title = self
            .catalog
            .rule_bindings
            .title_code(
                title_print["title_code"].as_str().unwrap_or_default(),
                title_print["title"].as_str().unwrap_or_default(),
            )?
            .map(TitleId);
        let controller = player_id(&object.controller)?;
        let mut abilities = Vec::new();
        for ability in self.internal_printed_abilities(holder)? {
            let source = self.internal_card_source(holder, ability.node.id, controller)?;
            abilities.push(RuntimeAbilityReference {
                holder: source.holder,
                instance: source.instance,
                definition: source.definition,
            });
        }
        let (attack, life) = if kind == CardKind::Follower && printed_only {
            // Non-field stat patches are not admitted; payment snapshots retain printed values.
            (
                Info::Present(Int(text(&printed["power"])?.parse().map_err(invalid)?)),
                Info::Present(Int(text(&printed["hp"])?.parse().map_err(invalid)?)),
            )
        } else if kind == CardKind::Follower {
            (
                Info::Present(Int(self.internal_numeric_stat(holder, Stat::Attack)?)),
                Info::Present(Int(self.internal_numeric_stat(holder, Stat::Life)?)),
            )
        } else {
            (Info::AbsentByRules, Info::AbsentByRules)
        };
        Ok(Characteristics {
            names: self.card_names(holder)?.into_iter().map(CardName).collect(),
            kind,
            traits,
            class,
            title,
            cost: Info::Present(Int(self.internal_effective_cost(holder)?)),
            original_cost: Int(super::super::cost::printed_cost(
                &self.internal_cost_print(holder)?["cost"],
            )?),
            attack,
            life,
            abilities,
            face: self.printed_face_id(&card, face)?,
            evolution: if object.state.is(Flag::SuperEvolved) {
                EvolutionState::SuperEvolved
            } else if object.state.evolved_with().is_some() {
                EvolutionState::Evolved
            } else {
                EvolutionState::Base
            },
            links: self.internal_evolution_link(holder)?,
        })
    }
}
