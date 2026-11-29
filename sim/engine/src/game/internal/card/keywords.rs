//! Current printed keyword authority and the CR 12.8.2 optional entry procedure.
use super::super::search::SearchArrival;
use super::super::{DecisionId, Execution, InputDomain, ObjectRef, Wait, grant, player_id};
use super::{Ability, Game, KeywordId, Located, Result, invalid, unsupported};
use crate::game::internal::player::CandidateLinks;
use crate::game::limit_break::FINAL_LIMIT_BREAK_POSSIBLE;
use crate::game::list;
use crate::ir::events::{banish as banish_header, discard as discard_header};
use crate::ir::lowering::PrintedKeyword;
use crate::ir::{Posture, PostureEvent, SourceSpan, ZoneKind, printed_keywords};
use alloc::collections::BTreeSet;
use core::slice::from_ref;
use serde_json::Value;
use serde_json::json;

impl Game {
    /// CR 14.4.3 reads Start Amulet from a deck card, where printed keywords are otherwise idle.
    pub(in crate::game) fn internal_start_amulet(&self, holder: &str) -> Result<Option<bool>> {
        if !self.card_runtime.is_loaded(&self.object(holder)?.card) {
            return Ok(None);
        }
        Ok(Some(
            self.internal_characteristic_abilities(holder)?
                .iter()
                .any(|ability| {
                    printed_keywords::card_declaration(&ability.node)
                        == Some(KeywordId::StartAmulet)
                }),
        ))
    }

    pub(in crate::game) fn internal_keywords(
        &self,
        holder: &str,
    ) -> Result<Option<BTreeSet<String>>> {
        if !self.card_runtime.is_empty() {
            self.require_internal_abilities(holder, "keyword availability")?;
            self.require_ability_sources("keyword availability")?;
        }
        let object = self.object(holder)?;
        let card = if let Some(copied) = &object.copied_characteristics {
            &copied.print.card
        } else {
            &self.information_source(holder)?.card
        };
        if !self.card_runtime.is_loaded(card) {
            return Ok(None);
        }
        let mut keywords = BTreeSet::new();
        if self.internal_racing_rush(holder)? && !self.internal_suppresses_racing(holder) {
            keywords.insert("rush".into());
        }
        for ability in self.internal_printed_abilities(holder)? {
            if let Some(keyword) = printed_keywords::card_declaration(&ability.node).and_then(
                |keyword| match keyword {
                    KeywordId::SingleDrive => Some("single_drive"),
                    KeywordId::TwinDrive => Some("twin_drive"),
                    KeywordId::Drain => Some("drain"),
                    KeywordId::Stack => Some("stack"),
                    KeywordId::StartAmulet => Some("start_amulet"),
                    KeywordId::FinalLimitBreakPossible => Some(FINAL_LIMIT_BREAK_POSSIBLE),
                    _ => grant::keyword(keyword),
                },
            ) {
                keywords.insert(keyword.into());
            }
        }
        keywords.extend(self.internal_static_keywords(holder)?);
        Ok(Some(keywords))
    }

    pub(in crate::game::internal) fn internal_racing_rush(&self, holder: &str) -> Result<bool> {
        let object = self.information_source(holder)?;
        Ok(object.zone == "field"
            && object.state["racing"] == true
            && list(&object.state["links"]["出走"]).iter().any(|resource| {
                resource
                    .as_str()
                    .is_some_and(|id| self.object(id).is_ok_and(|linked| linked.zone == "race"))
            }))
    }

    pub(in crate::game::internal) fn internal_ward_entry_choice(
        &mut self,
        execution: &mut Execution,
        holder: &str,
        search: Option<&SearchArrival>,
    ) -> Result<bool> {
        let reference = execution.reference(self, holder)?;
        if execution
            .ward_entries
            .iter()
            .any(|(object, _)| *object == reference)
        {
            return Ok(false);
        }
        let previous = self.object(holder)?;
        let face = Self::movement_face(previous, "field")?;
        let printed = self.catalog.face(&previous.card, face)?;
        let state = Self::moved_attributes(previous, printed, "field")?;
        // CR 12.8.2 uses the arriving information, including a reset of old-zone ability loss.
        let mut prospective = self.clone();
        let arrived = prospective.object_mut(holder)?;
        arrived.zone = "field".into();
        arrived.state = state;
        // Continuous selectors must see the same prospective zone membership as printed Ward.
        for player in prospective.state.players.values_mut() {
            for zone in player.zones.values_mut() {
                zone.retain(|id| id.as_str() != Some(holder));
            }
        }
        prospective
            .player_mut(&previous.controller)?
            .zones
            .entry("field".into())
            .or_default()
            .push(json!(holder));
        if prospective.object(holder)?.state["acted"] == true
            || !prospective.keywords(holder)?.contains("guard")
        {
            return Ok(false);
        }
        let position = if search.is_some() {
            None
        } else if previous.zone == "void" && previous.generation == 0 {
            Some(1)
        } else {
            Some(
                self.object_position(holder)?
                    .and_then(|position| position.checked_add(1))
                    .ok_or_else(|| invalid("Ward entry has no source zone position"))?,
            )
        };
        self.internal_wait(
            execution,
            DecisionId(0),
            player_id(&previous.controller)?,
            InputDomain::WardEntry {
                card: previous.card.clone(),
                name: prospective.card_name(holder)?,
                zone: previous.zone.clone(),
                position,
            },
            Wait::WardEntry {
                face: self.physical_card_face(holder)?,
                reference,
                links: CandidateLinks::capture(self, execution, [reference])?,
                search: search.cloned().map(Box::new),
            },
        )?;
        Ok(true)
    }

    pub(in crate::game::internal) fn internal_ward_entry_posture(
        &mut self,
        execution: &mut Execution,
        before: ObjectRef,
    ) -> Result<()> {
        if let Some(index) = execution
            .ward_entries
            .iter()
            .position(|(object, _)| *object == before)
        {
            let (_, acted) = execution.ward_entries.remove(index);
            if acted {
                let id = execution.object_id(before)?.to_owned();
                if !self.keywords(&id)?.contains("guard") {
                    return Err(invalid("Ward is unavailable after entry"));
                }
                self.change_posture(from_ref(&id), true, &json!({"rule":"12.8.2"}))?;
                execution.record_fact(
                    self,
                    super::Fact::Posture(PostureEvent {
                        object: execution.reference(self, &id)?,
                        before: Posture::Standing,
                        after: Posture::Acted,
                    }),
                );
            }
        }
        Ok(())
    }
}

pub(super) type PrintedCoordinate<'source> = (
    usize,
    &'source str,
    Option<&'source str>,
    u64,
    &'source str,
    Option<KeywordId>,
);

pub(super) fn check_card_coordinate<'source>(
    origins: &mut BTreeSet<PrintedCoordinate<'source>>,
    ordinal: usize,
    abilities: &'source [Located<Ability>],
    index: usize,
) -> Result<()> {
    let located = abilities
        .get(index)
        .ok_or_else(|| invalid("missing card ability"))?;
    let alternative = abilities
        .iter()
        .take(index)
        .any(|previous| hand_alternatives(previous, located))
        && abilities
            .iter()
            .filter(|other| other.source == located.source)
            .count()
            == 2;
    if alternative {
        return Ok(());
    }
    check_coordinate(
        origins,
        ordinal,
        &located.source,
        printed_keywords::card_declaration(&located.node),
    )
}

/// Two mutually exclusive typed headers may retain the one original printed coordinate.
fn hand_alternatives(left: &Located<Ability>, right: &Located<Ability>) -> bool {
    use crate::ir::{AbilityKind, AbilityOrigin, AbilityQualification};
    if left.source != right.source || left.node.source != right.node.source {
        return false;
    }
    let closed = |ability: &Ability| {
        ability.kind == AbilityKind::Triggered
            && ability.qualification == AbilityQualification::Ordinary
            && ability.active_zones == [ZoneKind::Hand]
            && matches!(ability.source.origin, AbilityOrigin::Printed { .. })
            && ability.event_captures.is_empty()
            && ability.declarations.is_empty()
            && ability
                .trigger
                .as_ref()
                .is_some_and(|trigger| trigger.limit.is_none())
    };
    if !closed(&left.node) || !closed(&right.node) {
        return false;
    }
    let discard = |ability: &Ability| {
        ability
            .trigger
            .as_ref()
            .and_then(discard_header::self_event)
            .is_some()
    };
    let banish = |ability: &Ability| {
        ability
            .trigger
            .as_ref()
            .and_then(banish_header::self_event)
            .is_some()
    };
    (discard(&left.node) && banish(&right.node)) || (banish(&left.node) && discard(&right.node))
}

pub(super) fn check_coordinate<'source>(
    origins: &mut BTreeSet<PrintedCoordinate<'source>>,
    ordinal: usize,
    source: &'source SourceSpan,
    keyword: Option<KeywordId>,
) -> Result<()> {
    let line = u64::from(source.line);
    let scope = source.scope.as_str();
    if line == 0
        || !origins.insert((
            ordinal,
            source.field.as_str(),
            source.section.as_deref(),
            line,
            scope,
            keyword,
        ))
        || origins.iter().any(
            |(other_face, other_field, other_section, other_line, other_scope, other_keyword)| {
                *other_face == ordinal
                    && *other_field == source.field
                    && *other_section == source.section.as_deref()
                    && *other_line == line
                    && *other_scope == scope
                    && (keyword.is_none() != other_keyword.is_none())
            },
        )
    {
        return Err(invalid("invalid or duplicate printed ability coordinate"));
    }
    Ok(())
}

pub(super) fn check(
    game: &Game,
    card: &str,
    located: &Located<Ability>,
    printed: &Value,
    keyword: KeywordId,
    pilot: bool,
) -> Result<()> {
    let card_type = printed["card_type"].as_str();
    let supported_kind = if matches!(keyword, KeywordId::Stack | KeywordId::StartAmulet) {
        matches!(card_type, Some("アミュレット" | "アミュレット・トークン"))
    } else {
        // A piloted vehicle is a follower this turn; its printed Storm or Rush applies then.
        (pilot
            && matches!(keyword, KeywordId::Storm | KeywordId::Rush)
            && matches!(card_type, Some("アミュレット" | "アミュレット・トークン")))
            || matches!(
                card_type,
                Some(
                    "フォロワー"
                        | "フォロワー・エボルヴ"
                        | "フォロワー・アドバンス"
                        | "フォロワー・トークン"
                )
            )
    };
    if !supported_kind {
        return Err(unsupported(
            "printed keyword requires its supported card kind",
        ));
    }
    if matches!(
        keyword,
        KeywordId::SingleDrive | KeywordId::TwinDrive | KeywordId::Drain | KeywordId::Stack
    ) && located
        .node
        .body
        .as_ref()
        .is_none_or(|body| body.steps.iter().any(|step| step.source != located.source))
    {
        return Err(invalid("keyword declaration source mismatch"));
    }
    let current = game
        .card_runtime
        .definitions
        .current
        .get(card)
        .ok_or_else(|| unsupported("printed keyword requires current declaration proof"))?;
    let proof = current
        .candidate
        .declaration_at(&located.source.author_path)
        .ok_or_else(|| invalid("missing printed keyword reference"))?;
    let index = proof
        .keywords()
        .iter()
        .position(|item| {
            matches!(
                (item, keyword),
                (PrintedKeyword::Stack, KeywordId::Stack)
                    | (PrintedKeyword::Ward, KeywordId::Ward)
                    | (PrintedKeyword::Aura, KeywordId::Aura)
                    | (PrintedKeyword::Storm, KeywordId::Storm)
                    | (PrintedKeyword::Rush, KeywordId::Rush)
                    | (PrintedKeyword::Bane, KeywordId::Bane)
                    | (PrintedKeyword::Drain, KeywordId::Drain)
                    | (PrintedKeyword::Intimidate, KeywordId::Intimidate)
                    | (PrintedKeyword::Assail, KeywordId::Assail)
                    | (PrintedKeyword::SingleDrive, KeywordId::SingleDrive)
                    | (PrintedKeyword::TwinDrive, KeywordId::TwinDrive)
                    | (PrintedKeyword::StartAmulet, KeywordId::StartAmulet)
                    | (
                        PrintedKeyword::FinalLimitBreakPossible,
                        KeywordId::FinalLimitBreakPossible
                    )
            )
        })
        .ok_or_else(|| invalid("foreign printed keyword"))?;
    if located.source.author_path != format!("{}/keywords/{index}", proof.source.author_path) {
        return Err(invalid("printed keyword element source mismatch"));
    }
    Ok(())
}
