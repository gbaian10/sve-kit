//! Location changes own handle issuance and revocation. Authority questions and events
//! retain physical references; only their viewer projections contain handle strings.

use super::Game;
use super::player::observation::{seat, viewer, zone_positions_visible};
use super::player::{ObjectHandle, Viewer};
use crate::random::Random;
use crate::{Result, invalid};
use alloc::collections::{BTreeMap, BTreeSet};
use core::fmt::Write as _;
use core::mem::take;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct Knowledge {
    pub(super) seen: BTreeMap<String, Value>,
    pub(super) faces: BTreeSet<KnownFace>,
    located: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    public_locations: BTreeMap<String, u64>,
    pub(super) carried: Vec<Value>,
    handles: BTreeMap<String, HandleEntry>,
    pub(super) issued: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(super) struct KnownFace {
    pub(super) card: String,
    pub(super) face: u64,
    pub(super) owner: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct HandleEntry {
    value: String,
    index: u64,
}

#[derive(Debug, Clone, Default)]
struct HandleSnapshot {
    issued: u64,
    handles: BTreeMap<String, HandleEntry>,
    faces: BTreeSet<KnownFace>,
}

/// Call-local knowledge boundary; never stored in an execution or event.
#[derive(Debug)]
pub(in crate::game) struct PublishedKnowledge(
    BTreeMap<String, HandleSnapshot>,
    super::player::events::PublishedEvents,
);

impl PublishedKnowledge {
    /// Other seats never saw an unplayed declaration: they keep the handles and faces they knew at
    /// its origin, and only the issuance high water mark, so identities are never reissued.
    pub(in crate::game) fn concealing(mut self, controller: &str, origin: &Self) -> Self {
        for (seat, known) in &mut self.0 {
            if seat == controller {
                continue;
            }
            let issued = known.issued;
            *known = origin.0.get(seat).cloned().unwrap_or_default();
            known.issued = known.issued.max(issued);
        }
        self
    }
}

impl Knowledge {
    pub(super) const fn located(&self) -> &BTreeSet<String> {
        &self.located
    }

    pub(super) fn knows_location(&self, id: &str) -> bool {
        self.located.contains(id)
    }

    pub(super) fn knows_public_location(&self, id: &str, generation: u64) -> bool {
        self.public_locations.get(id) == Some(&generation)
    }

    pub(super) fn record_public_location(&mut self, id: &str, generation: u64) {
        if self.knows_location(id) {
            self.public_locations.insert(id.into(), generation);
        }
    }

    pub(super) fn identity_period(&self, id: &str) -> Option<u64> {
        self.handles.get(id).map(|entry| entry.index)
    }

    pub(super) fn handle(&self, id: &str) -> Option<ObjectHandle> {
        self.handles
            .get(id)
            .map(|entry| ObjectHandle(entry.value.clone()))
    }

    fn locate(&mut self, id: &str, key: &Random, stream_start: u64) -> Result<()> {
        if !self.located.contains(id) {
            let next = self
                .issued
                .checked_add(1)
                .ok_or_else(|| invalid("player object handles exhausted"))?;
            let mut text = String::from("vobj:");
            let index = self
                .issued
                .checked_sub(stream_start)
                .ok_or_else(|| invalid("handle precedes its stream"))?;
            for byte in key.opaque_at(index) {
                write!(text, "{byte:02x}").map_err(invalid)?;
            }
            self.handles.insert(
                id.into(),
                HandleEntry {
                    value: text,
                    index: self.issued,
                },
            );
            self.issued = next;
            self.located.insert(id.into());
        }
        Ok(())
    }

    pub(super) fn forget_location(&mut self, id: &str) {
        self.public_locations.remove(id);
        self.remove_located_handle(id);
    }

    fn remove_located_handle(&mut self, id: &str) {
        self.located.remove(id);
        self.handles.remove(id);
    }
}

impl Game {
    /// A speculative opponent learns its own hand, evolution deck and public cards on a new
    /// stream. An older link must still expire even if its private card is dealt again.
    pub(super) fn rebuild_speculative_knowledge(&mut self, viewer: Viewer) -> Result<()> {
        let opponent = super::other(seat(viewer));
        let mut located = Vec::new();
        let mut public_locations = BTreeMap::new();
        for object in self.state.objects.values() {
            let privately_visible = object.controller == opponent
                && matches!(object.zone.as_str(), "hand" | "evolve_deck");
            if privately_visible
                || (self.player_knows_object(viewer, &object.id)
                    && self.public_card_disclosure(&object.id)?)
            {
                located.push(object.id.clone());
                if object.zone == "deck" {
                    public_locations.insert(object.id.clone(), object.generation);
                }
            }
        }
        let old = self.state.knowledge.entry(opponent.into()).or_default();
        *old = Knowledge {
            issued: old.issued,
            public_locations,
            ..Knowledge::default()
        };
        self.learn_members(opponent, &located, true)
    }

    /// Handles of the objects on this viewer's board right now. An erased object keeps its
    /// authority handle until its knowledge is cleared, but it is on no board.
    pub(in crate::game) fn observable_handles(
        &self,
        perspective: Viewer,
    ) -> BTreeSet<ObjectHandle> {
        self.state
            .knowledge
            .get(seat(perspective))
            .map(|known| {
                known
                    .handles
                    .iter()
                    .filter(|(id, _)| self.player_knows_object(perspective, id))
                    .map(|(_, entry)| ObjectHandle(entry.value.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(super) fn learn(&mut self, seat: &str, id: &str, located: bool) -> Result<()> {
        self.learn_members(seat, &[id.into()], located)
    }

    pub(super) fn learn_members(
        &mut self,
        seat: &str,
        ids: &[String],
        located: bool,
    ) -> Result<()> {
        let perspective = viewer(seat)?;
        let [first, second] = self
            .replay
            .deal
            .as_ref()
            .map_or([0; 2], |deal| deal.handles);
        let stream_start = match perspective {
            Viewer::P1 => first,
            Viewer::P2 => second,
        };
        let mut members = ids
            .iter()
            .filter(|id| self.state.objects.contains_key(id.as_str()))
            .map(|id| {
                located
                    .then(|| self.location_key(perspective, id))
                    .transpose()
                    .map(|key| (key, id.clone()))
            })
            .collect::<Result<Vec<_>>>()?;
        members.sort_by(|left, right| left.0.cmp(&right.0));
        let namespace = self.replay.handle_line.map_or_else(
            || format!("player-object-handles/{seat}"),
            |line| format!("player-object-handles/{seat}/branch/{line}"),
        );
        let key = self.state.rng.fork(&namespace);
        let origin = self.replay.node.as_deref().unwrap_or(&self.node);
        for (_, id) in members {
            let object = self.object(&id)?;
            let record = json!({"id":id,"card":object.card,"owner":object.owner,"from":origin});
            let physical = self.physical_card_face(&id)?;
            let face = KnownFace {
                card: physical.card,
                face: physical.face,
                owner: object.owner.clone(),
            };
            let knowledge = self.state.knowledge.entry(seat.into()).or_default();
            knowledge.seen.entry(id.clone()).or_insert(record);
            knowledge.faces.insert(face);
            if located {
                knowledge.locate(&id, &key, stream_start)?;
            }
        }
        Ok(())
    }

    pub(super) fn begin_replay_node(&mut self, node: usize) {
        let label = format!("n{node}");
        if self.replay.node.is_none() {
            for knowledge in self.state.knowledge.values_mut() {
                for memory in knowledge.seen.values_mut() {
                    memory["from"] = json!(label);
                }
            }
        }
        self.replay.node = Some(label);
    }

    pub(super) fn fork_replay_knowledge(&mut self, source: &Self, carry: bool, line: usize) {
        self.begin_replay_node(line);
        // Keep inherited handles. Fresh allocations must not reuse a sibling's handles.
        self.replay.handle_line = Some(line);
        if !carry {
            return;
        }
        for (seat, origin) in &source.state.knowledge {
            let target = self.state.knowledge.entry(seat.clone()).or_default();
            target.faces.extend(origin.faces.iter().cloned());
            for (id, memory) in &origin.seen {
                if !self.state.objects.contains_key(id)
                    || target.carried.iter().any(|entry| entry["object"] == *id)
                {
                    continue;
                }
                let remembered = target
                    .seen
                    .entry(id.clone())
                    .or_insert_with(|| memory.clone());
                target
                    .carried
                    .push(json!({"object": id, "from": remembered["from"]}));
            }
        }
    }

    fn location_key(&self, perspective: Viewer, id: &str) -> Result<(String, Option<u64>, String)> {
        let object = self.object(id)?;
        let mut position = None;
        if zone_positions_visible(&object.zone, object.controller == seat(perspective)) {
            let mut offset = 0_u64;
            for item in self.zone(&object.controller, &object.zone) {
                if item.id() == Some(id) {
                    position = Some(offset);
                    break;
                }
                let width = item
                    .observed_width()
                    .ok_or_else(|| invalid("invalid anonymous zone member"))?;
                offset = offset
                    .checked_add(width)
                    .ok_or_else(|| invalid("zone position overflow"))?;
            }
        }
        let source = self.information_source(id)?;
        let visible = json!({"card": object.card, "face":source.state.legacy_face(),
            "owner": object.owner, "controller":object.controller});
        Ok((
            format!("{}/{}", object.controller, object.zone),
            position,
            serde_json::to_string(&visible).map_err(invalid)?,
        ))
    }

    /// Resolve only a current viewer capability; consumers still validate their frozen domain.
    pub(in crate::game) fn resolve_player_object(
        &self,
        perspective: Viewer,
        handle: &ObjectHandle,
    ) -> Result<&str> {
        let knowledge = self
            .state
            .knowledge
            .get(seat(perspective))
            .ok_or_else(|| invalid("invalid player object handle"))?;
        knowledge
            .handles
            .iter()
            .find_map(|(id, value)| {
                (value.value == handle.as_str() && self.player_knows_object(perspective, id))
                    .then_some(id.as_str())
            })
            .ok_or_else(|| invalid("invalid player object handle"))
    }

    pub(in crate::game) fn published_knowledge(&self) -> PublishedKnowledge {
        PublishedKnowledge(
            self.state
                .knowledge
                .iter()
                .map(|(seat, known)| {
                    (
                        seat.clone(),
                        HandleSnapshot {
                            issued: known.issued,
                            handles: known.handles.clone(),
                            faces: known.faces.clone(),
                        },
                    )
                })
                .collect(),
            self.player_events.published(),
        )
    }

    pub(in crate::game) fn restore_player_state(
        &mut self,
        mut target: Self,
        published: &PublishedKnowledge,
    ) -> Result<()> {
        // The child snapshot can already contain disclosures from its parent.
        self.player_notices
            .truncate_pending_to(&target.player_notices);
        target.state.ir_epoch = self.state.ir_epoch.max(target.state.ir_epoch);
        target.replay.clone_from(&self.replay);
        if self.replay.handle_line.is_some() {
            for (seat, branch) in &self.state.knowledge {
                let knowledge = target.state.knowledge.entry(seat.clone()).or_default();
                for entry in &branch.carried {
                    let Some(id) = entry["object"].as_str() else {
                        continue;
                    };
                    if let Some(memory) = branch.seen.get(id)
                        && target.state.objects.contains_key(id)
                        && !knowledge.carried.iter().any(|saved| saved["object"] == id)
                    {
                        knowledge
                            .seen
                            .entry(id.into())
                            .or_insert_with(|| memory.clone());
                        knowledge.carried.push(entry.clone());
                    }
                }
            }
        }
        for (seat, previous) in &published.0 {
            let knowledge = target.state.knowledge.entry(seat.clone()).or_default();
            knowledge.issued = knowledge.issued.max(previous.issued);
            knowledge.faces.extend(previous.faces.iter().cloned());
            {
                let interrupted = knowledge
                    .located
                    .iter()
                    .filter(|id| {
                        knowledge.handles.get(*id).is_none_or(|entry| {
                            entry.index < previous.issued
                                && Some(entry) != previous.handles.get(*id)
                        })
                    })
                    .cloned()
                    .collect::<Vec<_>>();
                for id in &interrupted {
                    // Reissuing a handle does not change what the restored position discloses.
                    knowledge.remove_located_handle(id);
                }
                target.learn_members(seat, &interrupted, true)?;
            }
        }
        target.player_events.restore(&published.1);
        // Keep the delivery counter from the live channels.
        target.player_notices = take(&mut self.player_notices);
        *self = target;
        Ok(())
    }
}
