//! Effective printed definitions are resolved once at the catalogue boundary.
use super::super::admission::PlannedAbility;
use super::super::grant::EffectiveAbility;
use super::{Game, Result, invalid, player_id};
use crate::EngineFailure;
use crate::catalog::PrintingSlot;
use crate::game::Object;
use crate::game::internal::admission::AdmittedCard;
use crate::game::internal::memo::memoized;
use crate::game::limit_break::TREASURE;
use crate::game::memo::Shared;
use crate::game::object_state::Flag;
use crate::game::object_table::{Locate, ObjectIdentities, ObjectSlot};
use crate::ir::names;
use crate::ir::{
    Ability, AssociationId, CardKind, CardName, Characteristics, ClassId, EvolutionState,
    Generation, Info, Int, KeywordId, ObjectRef, RuntimeAbilityReference, Stat, TitleId, TraitId,
};
use alloc::sync::Arc;
use serde_json::Value;

/// A current printed ability, and the single-event abilities a compound trigger is planned as.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::game::internal) struct PrintedPlan {
    ability: PlannedAbility,
    alternatives: Option<Vec<PlannedAbility>>,
}

impl PrintedPlan {
    pub(in crate::game::internal) fn new(ability: PlannedAbility) -> Self {
        let alternatives = ability.compound_alternatives();
        Self {
            ability,
            alternatives,
        }
    }
}

/// One face's current printed abilities in one admitted variant, with the facts that read
/// nothing else: a holder's facts share these lists instead of rebuilding them on each change.
#[derive(Debug, PartialEq)]
pub(in crate::game::internal) struct PrintedSet {
    plans: Shared<PrintedPlan>,
    /// `plans` with compound triggers split: the holder's printed abilities.
    abilities: Shared<PlannedAbility>,
    /// The local abilities when nothing is granted.
    local: Shared<EffectiveAbility>,
    /// The effective abilities when `local` is all there is.
    effective: Shared<EffectiveAbility>,
}

impl PrintedSet {
    pub(in crate::game::internal) fn new(plans: Shared<PrintedPlan>) -> Self {
        let abilities: Vec<PlannedAbility> = PlansMatching {
            plans: plans.clone(),
            next: 0,
            alternative: 0,
            include: |_: &Ability| true,
        }
        .collect();
        let local: Vec<EffectiveAbility> = abilities
            .iter()
            .cloned()
            .map(EffectiveAbility::from)
            .collect();
        let effective = local
            .iter()
            .flat_map(|ability| {
                ability
                    .definition
                    .clone()
                    .event_alternatives()
                    .map(EffectiveAbility::from)
            })
            .collect();
        Self {
            plans,
            abilities: Shared::new(abilities),
            local: Shared::new(local),
            effective: Shared::new(effective),
        }
    }

    pub(in crate::game::internal) const fn local(&self) -> &Shared<EffectiveAbility> {
        &self.local
    }

    pub(in crate::game::internal) const fn effective(&self) -> &Shared<EffectiveAbility> {
        &self.effective
    }
}

/// The planned abilities of the printed abilities `include` accepts, compound triggers split.
struct PlansMatching<F> {
    plans: Shared<PrintedPlan>,
    next: usize,
    // The next alternative of an accepted compound trigger; zero before a plan is examined.
    alternative: usize,
    include: F,
}

impl<F: Fn(&Ability) -> bool> Iterator for PlansMatching<F> {
    type Item = PlannedAbility;

    fn next(&mut self) -> Option<PlannedAbility> {
        loop {
            let plan = self.plans.get(self.next)?;
            if self.alternative == 0 && !(self.include)(&plan.ability.node) {
                self.next = self.next.saturating_add(1);
                continue;
            }
            let Some(alternatives) = &plan.alternatives else {
                self.next = self.next.saturating_add(1);
                return Some(plan.ability.clone());
            };
            if let Some(alternative) = alternatives.get(self.alternative) {
                self.alternative = self.alternative.saturating_add(1);
                return Some(alternative.clone());
            }
            self.next = self.next.saturating_add(1);
            self.alternative = 0;
        }
    }
}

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
    pub(in crate::game::internal) fn internal_ub_enabled(
        &self,
        holder: impl Locate,
    ) -> Result<bool> {
        let player = self.player(&self.object(holder)?.controller)?;
        Ok(player.construction == "title"
            && self
                .catalog
                .rule_bindings
                .capability(&player.title_code, "ub_enabled"))
    }
    pub(in crate::game) fn require_internal_abilities(
        &self,
        holder: impl Locate,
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
        if object.uses_unmodified_front_face() && self.is_object_printing_loaded(object) {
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
        holder: impl Locate,
    ) -> Result<bool> {
        let (_, _, slot) = self.effective_print(self.object(holder)?)?;
        Ok(self.card_runtime.is_loaded(slot))
    }

    pub(in crate::game::internal) fn internal_effective_print(
        &self,
        holder: impl Locate,
    ) -> Result<(String, usize)> {
        let (card, face, _) = self.effective_print(self.object(holder)?)?;
        Ok((card.into(), face))
    }

    pub(in crate::game::internal) fn effective_print<'game>(
        &'game self,
        object: &'game Object,
    ) -> Result<(&'game str, usize, Option<PrintingSlot>)> {
        let effective = if let Some(form_id) = object.state.evolved_with() {
            let form_slot = self.locate(form_id)?;
            let form = self.object(form_slot)?;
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
                // A restored form's embedded ID can name another entry; its type is read there.
                || !self
                    .object_type(if form.id == form_id {
                        form_slot
                    } else {
                        self.locate(&form.id)?
                    })?
                    .contains("エボルヴ")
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
            let copied_slot = self.catalog.printing_slot(&copied.print.card);
            self.catalog
                .face_at(copied_slot, &copied.print.card, copied.print.face)?;
            return Ok((&copied.print.card, copied.print.face, copied_slot));
        }
        Ok((&effective.card, face, slot))
    }

    pub(in crate::game::internal) fn internal_printed_abilities(
        &self,
        holder: impl Locate,
    ) -> Result<Shared<PlannedAbility>> {
        let holder = self.locate(holder)?;
        memoized(
            self.content(),
            holder,
            |facts| &mut facts.printed,
            || {
                Ok(self
                    .printed_set(holder)?
                    .map_or_else(Shared::empty, |set| set.abilities.clone()))
            },
        )
    }

    pub(in crate::game::internal) fn printed_ability_plans_matching<'game, F>(
        &'game self,
        holder: ObjectSlot,
        include: F,
    ) -> Result<impl Iterator<Item = PlannedAbility> + use<'game, F>>
    where
        F: Fn(&Ability) -> bool + 'game,
    {
        // Callers filter the abilities a card prints, before compound triggers are split.
        Ok(PlansMatching {
            plans: self
                .printed_set(holder)?
                .map_or_else(Shared::empty, |set| set.plans.clone()),
            next: 0,
            alternative: 0,
            include,
        })
    }

    /// The admitted variant of the holder's current printed abilities, empty when none acts now;
    /// `None` when its face prints none or they are silenced, suppressed or inactive.
    pub(in crate::game::internal) fn printed_set(
        &self,
        holder: ObjectSlot,
    ) -> Result<Option<Arc<PrintedSet>>> {
        memoized(
            self.content(),
            holder,
            |facts| &mut facts.printed_set,
            || {
                let object = self.object(holder)?;
                if self.treasure_abilities_inactive(holder)? {
                    return Ok(None);
                }
                let ub_enabled = self.internal_ub_enabled(holder)?;
                Ok(self
                    .characteristic_program(holder)?
                    .and_then(|(program, face)| {
                        program.printed_set(face, object.zone == "field", ub_enabled)
                    }))
            },
        )
    }

    // A card can have a printed keyword while its zone prevents that keyword from acting.
    pub(in crate::game::internal) fn internal_characteristic_abilities(
        &self,
        holder: impl Locate,
    ) -> Result<&[PlannedAbility]> {
        let holder = self.locate(holder)?;
        Ok(self
            .characteristic_program(holder)?
            .map_or(&[][..], |(program, face)| program.face_abilities(face)))
    }

    /// The admitted program and face whose printed abilities the holder has now; none when it
    /// prints none or they are silenced or suppressed.
    fn characteristic_program(&self, holder: ObjectSlot) -> Result<Option<(&AdmittedCard, usize)>> {
        let object = self.object(holder)?;
        if self.card_runtime.is_empty() {
            if !object.state.is(Flag::Silenced) {
                self.internal_effective_print(holder)?;
            }
            return Ok(None);
        }
        let (card, face, slot) = self.effective_print(object)?;
        let Some(program) = slot.and_then(|slot| self.card_runtime.definitions.admitted_card(slot))
        else {
            self.require_object_abilities(object, "printed ability set")?;
            let printed = self.catalog.face_at(slot, card, face)?;
            if printed["text"].as_str() == Some("")
                && printed["sections"].as_array().is_some_and(Vec::is_empty)
            {
                return Ok(None);
            }
            return Err(unavailable(
                card,
                face,
                self.slot_id(holder)?,
                object.generation,
                "printed ability set",
            ));
        };
        if object.state.is(Flag::Silenced) || self.internal_suppresses_printed(holder, card, face) {
            return Ok(None);
        }
        Ok(Some((program, face)))
    }

    pub(in crate::game::internal) fn internal_print_has_keyword(
        &self,
        card: &str,
        face: usize,
        keyword: KeywordId,
    ) -> bool {
        self.card_runtime
            .definitions
            .admitted_card_for(&self.catalog, card)
            .is_some_and(|program| {
                program.face_abilities(face).iter().any(|ability| {
                    ability.printed_keyword() == Some(keyword)
                        || super::super::search::has_keyword(&ability.node, keyword)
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
        printing: Option<PrintingSlot>,
        field: bool,
    ) -> Result<impl Iterator<Item = &str>> {
        let program = printing.and_then(|slot| self.card_runtime.definitions.admitted_card(slot));
        if program.is_none() {
            let printed = self.catalog.face(card, face)?;
            if printed["text"].as_str() != Some("")
                || !printed["sections"].as_array().is_some_and(Vec::is_empty)
            {
                return Err(super::unsupported(&format!(
                    "unloaded whole card {card}/{face}, query complete card names: current ability definitions unavailable"
                )));
            }
        }
        Ok(program
            .map_or(&[][..], |program| program.face_abilities(face))
            .iter()
            .filter(move |ability| field || ability.node.active_zones == names::ALL_ZONES)
            .filter_map(|ability| names::name(&ability.node).map(|name| name.0.as_str())))
    }

    pub(in crate::game::internal) fn internal_current_reference(
        &mut self,
        holder: &str,
    ) -> Result<ObjectRef> {
        let identities = self.internal_identities()?;
        self.current_reference_in(holder, &identities)
    }

    pub(in crate::game::internal) fn current_reference_in(
        &self,
        holder: &str,
        identities: &ObjectIdentities,
    ) -> Result<ObjectRef> {
        let id = identities
            .number(holder)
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
        let object = self.object(holder)?;
        let copied = object.copied_characteristics.is_some();
        // Raised after the title lookup below, so an invalid controller never hides its errors.
        let controller = player_id(&object.controller);
        let evolution = if object.state.is(Flag::SuperEvolved) {
            EvolutionState::SuperEvolved
        } else if object.state.evolved_with().is_some() {
            EvolutionState::Evolved
        } else {
            EvolutionState::Base
        };
        let (card, face) = self.internal_effective_print(holder)?;
        let catalog = Arc::clone(&self.catalog);
        let printed = self.face_in(&catalog, holder)?;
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
            self.card_traits(holder)?
                .iter()
                .cloned()
                .map(TraitId)
                .collect()
        };
        let class = Some(ClassId(text(&printed["card_class"])?.into()));
        let title_print = if copied {
            let (physical_card, physical_face) = self.physical_information_print(holder)?;
            catalog.face(physical_card, physical_face)?
        } else {
            printed
        };
        let title = catalog
            .rule_bindings
            .title_code(
                title_print["title_code"].as_str().unwrap_or_default(),
                title_print["title"].as_str().unwrap_or_default(),
            )?
            .map(TitleId);
        let controller = controller?;
        let mut abilities = Vec::new();
        let printed_abilities = self.internal_printed_abilities(holder)?;
        if !printed_abilities.is_empty() {
            let at = self.printed_holder(holder)?;
            for ability in &printed_abilities {
                let source = self.printed_source(&at, ability.node.id, controller)?;
                abilities.push(RuntimeAbilityReference {
                    holder: source.holder,
                    instance: source.instance,
                    definition: source.definition,
                });
            }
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
            original_cost: Int(self.internal_printed_cost(holder)?.amount()?),
            attack,
            life,
            abilities,
            face: self.printed_face_id(&card, face)?,
            evolution,
            links: self.internal_evolution_link(holder)?,
        })
    }
}
