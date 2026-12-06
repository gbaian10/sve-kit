#![expect(
    clippy::indexing_slicing,
    reason = "Validated JSON uses total read indexing; writes target constructed objects."
)]
use core::fmt::Write as _;

use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use super::turn_state::SavedOutcome;
use super::{Game, Member, View, Zone, int};
use crate::{EngineFailure, Result, invalid};

impl Game {
    /// The actual outgoing packet. No adapter applies a second visibility filter.
    ///
    /// # Errors
    /// A visible card is not in the supplied snapshot or its effects cannot be inspected.
    pub fn projection(&self, view: View) -> Result<Value> {
        self.project(view).map_err(|error| match error {
            EngineFailure::Unsupported(_)
                if !self.card_runtime.is_empty() && view.player().is_some() =>
            {
                EngineFailure::Unsupported(
                    "current projection requires unavailable abilities".into(),
                )
            }
            other @ (EngineFailure::IllegalPlay(_)
            | EngineFailure::Unsupported(_)
            | EngineFailure::Invalid(_)
            | EngineFailure::AuthorizationIntegrity(_)
            | EngineFailure::Invariant(_)) => other,
        })
    }

    fn project(&self, view: View) -> Result<Value> {
        let seat = view.player();
        let mut packet = json!({"version":"astra-state/1","turn":self.state.turn,"room":self.state.room,"objects":{}});
        packet["game"] = json!(SavedOutcome::from(self.state.game));
        for player in ["P1", "P2"] {
            let data = self.player(player)?;
            let mut value = json!({"leader":data.leader,"pp":data.pp,"ep":data.ep,"sep":data.sep,"construction":data.construction,"title":data.title,"title_code":data.title_code});
            if (self
                .state
                .room
                .as_ref()
                .is_some_and(|room| room.open_decklists())
                || seat.is_none()
                || seat == Some(player))
                && !data.deck_list.is_null()
            {
                value["deck_list"] = data.deck_list.clone();
            }
            for (zone, items) in data.zones.iter() {
                let zone = zone.name();
                if zone == "void" {
                    continue;
                }
                let mut visible = Vec::new();
                for item in items {
                    let Some(id) = item.id() else {
                        visible.push(json!(item));
                        continue;
                    };
                    let can_see = seat.is_none_or(|seat| {
                        self.state
                            .knowledge
                            .get(seat)
                            .is_some_and(|k| k.knows_location(id))
                    });
                    if can_see {
                        let object = self.object(id)?;
                        let mut card = object.state.to_legacy();
                        card["id"] = json!(id);
                        card["card"] = json!(object.card);
                        card["name"] = json!(self.card_name(id)?);
                        card["face"] = self.information_source(id)?.state.legacy_face();
                        card["generation"] = json!(object.generation);
                        card["damage"] =
                            json!(int(&card["max_hp"]).saturating_sub(int(&card["hp"])));
                        if zone == "field" {
                            card["boxed"] = json!(self.internal_boxed(id));
                            card["traits"] = json!(self.card_traits(id)?);
                            card["keywords"] = json!(
                                self.keywords(id)?
                                    .iter()
                                    .map(|id| self.catalog.keyword_name(id))
                                    .collect::<Vec<_>>()
                            );
                        }
                        self.catalog.export_counters(&mut card);
                        packet["objects"][id] = card;
                        visible.push(json!(id));
                    } else {
                        visible.push(json!({"filler":1_i64}));
                    }
                }
                value[zone] = json!(visible);
                value[format!("{zone}_count")] =
                    json!(items.iter().map(Member::count).sum::<i64>());
            }
            packet[player] = value;
        }
        packet["semantic_state"] = self.semantic_projection(view);
        let knowledge = seat.and_then(|seat| self.state.knowledge.get(seat));
        packet["knowledge"] = knowledge.map_or_else(||json!({"identifiable":self.state.objects.keys().collect::<Vec<_>>(),"carried":[]}),|knowledge|json!({"identifiable":knowledge.seen.keys().collect::<Vec<_>>(),"located":knowledge.located(),"carried":knowledge.carried}));
        packet["known_cards"] = knowledge.map_or_else(||json!([]),|knowledge| {
            json!(
                knowledge
                    .seen
                    .values()
                    .map(|value| json!({"id":value["id"],"card":value["card"],"owner":value["owner"]}))
                    .collect::<Vec<_>>()
            )
        });
        packet["awaiting"] = if self.typed.is_some() || self.internal_decision(view).is_some() {
            self.internal_decision_packet(view)
        } else if self.card_runtime.checkpoint.is_some() || self.card_runtime.has_pending() {
            Value::Null
        } else {
            self.awaited(view)?
        };
        if seat.is_none_or(|seat| self.input_point().is_some_and(|(actor, _)| actor == seat)) {
            packet["legal"] = json!(self.legal_actions()?);
        }
        packet["flow"] = json!(self.state.flow);
        if self.state.flow.opening().is_some()
            && let Some(viewer) = seat
            && let Some(selections) = packet["flow"]["selections"].as_object_mut()
        {
            selections.retain(|controller, _| controller == viewer);
        }
        normalize_origins(&mut packet["flow"]);
        Ok(packet)
    }

    fn semantic_projection(&self, view: View) -> Value {
        let mut semantic = json!({"pending_triggers":[],"counters_this_turn":self.state.counters});
        semantic["turn_schedule"] = json!(self.state.schedule);
        for (key, count) in &self.state.counters {
            if let Some((controller, name)) = key.split_once('.')
                && matches!(controller, "P1" | "P2")
            {
                semantic["counters_this_turn"][controller][name] = json!(count);
            }
        }
        semantic["continuous_effects"] = json!([]);
        semantic["event_occurrences"] = json!(
            self.state
                .event_occurrences
                .values()
                .filter(|entry| self.visible_references(&json!(entry.subject), view))
                .collect::<Vec<_>>()
        );
        semantic["delayed_triggers"] = json!([]);
        semantic["used_this_turn"] = json!([]);
        // Only the public fact that layers exist; effect and execution identities stay authority-only.
        if self.internal_numeric_active() {
            semantic["typed_numeric_layers"] = json!(true);
        }
        semantic
    }

    fn visible_references(&self, value: &Value, view: View) -> bool {
        match value {
            Value::String(id) if self.state.objects.contains_key(id) => {
                view.player().is_none_or(|seat| {
                    self.state
                        .knowledge
                        .get(seat)
                        .is_some_and(|k| k.seen.contains_key(id))
                })
            }
            Value::Array(items) => items.iter().all(|item| self.visible_references(item, view)),
            Value::Object(fields) => fields.iter().all(|(key, member)| {
                self.visible_references(&json!(key), view) && self.visible_references(member, view)
            }),
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => true,
        }
    }

    fn awaited(&self, view: View) -> Result<Value> {
        let Some((seat, stop)) = self.input_point() else {
            return Ok(Value::Null);
        };
        if view.player().is_some_and(|viewer| viewer != seat) {
            return Ok(json!({"by":seat}));
        }
        let choices = self.legal_actions()?;
        Ok(json!({"by":seat,"at":stop.name(),"choices":choices}))
    }

    /// Reads a public zone count or a path from the packet used by clients.
    /// Counts do not imply that abilities are loaded.
    ///
    /// # Errors
    /// When packet serialization cannot inspect a visible card.
    pub fn query(&self, view: View, path: &str) -> Result<Option<Value>> {
        if let Some((seat, key)) = path.split_once('.')
            && matches!(seat, "P1" | "P2")
            && let Some(zone) = key.strip_suffix("_count")
            && zone != "void"
            && Zone::parse(zone).is_some_and(|kind| {
                self.player(seat)
                    .is_ok_and(|player| player.zones.get(kind).is_some())
            })
        {
            return Ok(Some(json!(self.zone_count(seat, zone))));
        }
        Ok(Self::packet_query(&self.projection(view)?, path))
    }

    /// Traverses object fields or a zone member identified by its public id.
    #[must_use]
    pub fn packet_query(packet: &Value, path: &str) -> Option<Value> {
        let mut current = packet;
        for part in path.split('.') {
            current = if let Some(items) = current.as_array() {
                {
                    items.iter().find(|item| item.as_str() == Some(part))?;
                    packet.get("objects")?.get(part)?
                }
            } else {
                current.get(part)?
            };
        }
        Some(current.clone())
    }

    /// Semantic hash of all authoritative rule state, including continuations and randomness.
    ///
    /// # Errors
    /// When serialization fails.
    pub fn digest(&self) -> Result<String> {
        if self.typed.is_some() || !self.card_runtime.is_empty() {
            return Err(invalid(
                "internal IR executions and loaded cards have no digest format",
            ));
        }
        self.normalized_state_digest()
    }

    pub(super) fn normalized_state_digest(&self) -> Result<String> {
        let mut value = serde_json::to_value(&self.state).map_err(invalid)?;
        normalize_origins(&mut value);
        if let Some(observers) = value["knowledge"].as_object_mut() {
            for knowledge in observers.values_mut() {
                if let Some(seen) = knowledge["seen"].as_object_mut() {
                    for entry in seen.values_mut() {
                        entry["from"] = json!("origin");
                    }
                }
                if let Some(carried) = knowledge["carried"].as_array_mut() {
                    for entry in carried {
                        entry["from"] = json!("origin");
                    }
                }
            }
        }
        let bytes = serde_json::to_vec(&json!({"version":"astra-digest/1","state":value}))
            .map_err(invalid)?;
        let mut hex = String::new();
        for byte in Sha256::digest(bytes) {
            write!(hex, "{byte:02x}").map_err(invalid)?;
        }
        Ok(hex)
    }
}

fn normalize_origins(root: &mut Value) {
    match root {
        Value::Object(map) => {
            for (key, value) in map {
                if key == "cause" && (value.is_object() || value.is_string()) {
                    *value = json!("origin");
                } else {
                    normalize_origins(value);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                normalize_origins(item);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}
