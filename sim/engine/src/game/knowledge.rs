//! Location changes own handle issuance and revocation. Authority questions and events
//! retain physical references; only their viewer projections contain handle strings.

use super::player::observation::{seat, viewer, zone_positions_visible};
use super::player::{ObjectHandle, Viewer};
use super::player_state::Seat;
use super::{Game, Object};
use crate::random::Random;
use crate::{Result, invalid};
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::sync::Arc;
use core::fmt::{self, Write as _};
use core::iter::once;
use core::mem::take;
use core::result;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

/// Each seat is shared until written, so cloning a position does not copy either seat.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ViewerKnowledge {
    #[serde(
        rename = "P1",
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    p1: Option<Arc<Knowledge>>,
    #[serde(
        rename = "P2",
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    p2: Option<Arc<Knowledge>>,
}

/// A seat may be absent from a save, but a present seat must hold knowledge, as the old map did.
fn present<'de, D>(deserializer: D) -> result::Result<Option<Arc<Knowledge>>, D::Error>
where
    D: Deserializer<'de>,
{
    Knowledge::deserialize(deserializer).map(|known| Some(Arc::new(known)))
}

impl ViewerKnowledge {
    pub(super) fn get(&self, seat: &str) -> Option<&Knowledge> {
        self.at(Seat::parse(seat)?)
    }

    pub(super) fn get_mut(&mut self, seat: &str) -> Option<&mut Knowledge> {
        self.at_mut(Seat::parse(seat)?).as_mut().map(Arc::make_mut)
    }

    fn at(&self, seat: Seat) -> Option<&Knowledge> {
        match seat {
            Seat::P1 => self.p1.as_deref(),
            Seat::P2 => self.p2.as_deref(),
        }
    }

    const fn at_mut(&mut self, seat: Seat) -> &mut Option<Arc<Knowledge>> {
        match seat {
            Seat::P1 => &mut self.p1,
            Seat::P2 => &mut self.p2,
        }
    }

    pub(super) fn ensure(&mut self, seat: Seat) -> &mut Knowledge {
        Arc::make_mut(self.at_mut(seat).get_or_insert_with(Arc::default))
    }

    fn iter(&self) -> impl Iterator<Item = (Seat, &Knowledge)> {
        Seat::ALL
            .into_iter()
            .filter_map(|seat| Some((seat, self.at(seat)?)))
    }

    pub(super) fn iter_mut(&mut self) -> impl Iterator<Item = (Seat, &mut Knowledge)> {
        [(Seat::P1, &mut self.p1), (Seat::P2, &mut self.p2)]
            .into_iter()
            .filter_map(|(seat, known)| Some((seat, Arc::make_mut(known.as_mut()?))))
    }

    pub(super) fn values_mut(&mut self) -> impl Iterator<Item = &mut Knowledge> {
        self.iter_mut().map(|(_, known)| known)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct Knowledge {
    seen: Arc<BTreeMap<Arc<str>, SeenCard>>,
    faces: Arc<BTreeSet<KnownFace>>,
    located: Arc<BTreeSet<Arc<str>>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    public_locations: Arc<BTreeMap<Arc<str>, u64>>,
    #[expect(
        clippy::rc_buffer,
        reason = "Replay branches append to their own copy of the shared history."
    )]
    carried: Arc<Vec<CarriedCard>>,
    handles: Arc<BTreeMap<Arc<str>, HandleEntry>>,
    issued: HandleHighWater,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
enum SeenCard {
    Card(CardMemory),
    // Old saves stored arbitrary JSON at this boundary.
    Legacy(Arc<Value>),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CardMemory {
    card: Arc<str>,
    from: Arc<str>,
    id: Arc<str>,
    owner: Arc<str>,
}

impl SeenCard {
    fn origin(&self) -> MemoryOrigin {
        match self {
            Self::Card(memory) => MemoryOrigin::Node(Arc::clone(&memory.from)),
            Self::Legacy(memory) => MemoryOrigin::Legacy(Arc::new(memory["from"].clone())),
        }
    }

    fn set_origin(&mut self, origin: &Arc<str>) {
        match self {
            Self::Card(memory) => memory.from = Arc::clone(origin),
            Self::Legacy(memory) => Arc::make_mut(memory)["from"] = json!(origin),
        }
    }

    fn projection(&self) -> Value {
        match self {
            Self::Card(memory) => json!({"id":memory.id,"card":memory.card,"owner":memory.owner}),
            Self::Legacy(memory) => {
                json!({"id":memory["id"],"card":memory["card"],"owner":memory["owner"]})
            }
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
enum MemoryOrigin {
    Node(Arc<str>),
    Legacy(Arc<Value>),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
enum CarriedCard {
    Card(CarriedMemory),
    Legacy(Arc<Value>),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CarriedMemory {
    from: MemoryOrigin,
    object: Arc<str>,
}

impl CarriedCard {
    fn object(&self) -> Option<&str> {
        match self {
            Self::Card(memory) => Some(&memory.object),
            Self::Legacy(memory) => memory["object"].as_str(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(super) struct KnownFace {
    pub(super) card: Arc<str>,
    pub(super) face: u64,
    pub(super) owner: Arc<str>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct HandlePeriod(u64);

#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct HandleHighWater(u64);

// Diagnostics keep printing the bare counters they showed before these types existed.
impl fmt::Debug for HandlePeriod {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.0, f)
    }
}

impl fmt::Debug for HandleHighWater {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.0, f)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct HandleEntry {
    value: Arc<str>,
    index: HandlePeriod,
}

#[derive(Debug, Clone, Default)]
struct PublishedSeat {
    issued: HandleHighWater,
    handles: Arc<BTreeMap<Arc<str>, HandleEntry>>,
    faces: Arc<BTreeSet<KnownFace>>,
}

/// Call-local knowledge boundary; never stored in an execution or event.
#[derive(Debug)]
pub(in crate::game) struct PublishedKnowledge {
    seats: [Option<PublishedSeat>; 2],
    events: super::player::events::PublishedEvents,
}

impl PublishedKnowledge {
    /// The opposing seat keeps the handles and faces from before the declaration and the live
    /// high water mark. Even hidden allocations must not be issued again.
    pub(in crate::game) fn concealing(mut self, controller: &str, origin: &Game) -> Self {
        for (seat, known) in Seat::ALL.into_iter().zip(&mut self.seats) {
            let Some(known) = known.as_mut().filter(|_| seat.name() != controller) else {
                continue;
            };
            let issued = known.issued;
            *known = origin
                .state
                .knowledge
                .at(seat)
                .map(Knowledge::published)
                .unwrap_or_default();
            known.issued = known.issued.max(issued);
        }
        self
    }
}

impl Knowledge {
    fn published(&self) -> PublishedSeat {
        PublishedSeat {
            issued: self.issued,
            handles: Arc::clone(&self.handles),
            faces: Arc::clone(&self.faces),
        }
    }

    pub(super) fn faces(&self) -> impl Iterator<Item = &KnownFace> {
        self.faces.iter()
    }

    pub(super) fn projection(&self) -> (Value, Value) {
        (
            json!({
                "identifiable": self.seen.keys().collect::<Vec<_>>(),
                "located": self.located,
                "carried": self.carried,
            }),
            Value::Array(self.seen.values().map(SeenCard::projection).collect()),
        )
    }

    pub(super) fn remembers(&self, id: &str) -> bool {
        self.seen.contains_key(id)
    }

    pub(super) fn knows_location(&self, id: &str) -> bool {
        self.located.contains(id)
    }

    pub(super) fn knows_public_location(&self, id: &str, generation: u64) -> bool {
        self.public_locations.get(id) == Some(&generation)
    }

    pub(super) fn record_public_location(&mut self, id: &str, generation: u64) {
        if let Some(id) = self.located.get(id)
            && !self.knows_public_location(id, generation)
        {
            Arc::make_mut(&mut self.public_locations).insert(Arc::clone(id), generation);
        }
    }

    pub(super) const fn issuance_high_water(&self) -> HandleHighWater {
        self.issued
    }

    pub(super) fn identity_period(&self, id: &str) -> Option<HandlePeriod> {
        self.handles.get(id).map(|entry| entry.index)
    }

    pub(super) fn handle(&self, id: &str) -> Option<ObjectHandle> {
        self.handles
            .get(id)
            .map(|entry| ObjectHandle(Arc::clone(&entry.value)))
    }

    fn remember(&mut self, id: &str, card: &str, face: u64, owner: &str, origin: &Arc<str>) {
        let (card, owner) = match self.seen.get(id) {
            Some(SeenCard::Card(memory)) if *memory.card == *card && *memory.owner == *owner => {
                (Arc::clone(&memory.card), Arc::clone(&memory.owner))
            }
            Some(_) => (Arc::from(card), Arc::from(owner)),
            None => {
                let (card, owner) = (Arc::<str>::from(card), Arc::<str>::from(owner));
                let id = Arc::<str>::from(id);
                Arc::make_mut(&mut self.seen).insert(
                    Arc::clone(&id),
                    SeenCard::Card(CardMemory {
                        card: Arc::clone(&card),
                        from: Arc::clone(origin),
                        id,
                        owner: Arc::clone(&owner),
                    }),
                );
                (card, owner)
            }
        };
        let face = KnownFace { card, face, owner };
        if !self.faces.contains(&face) {
            Arc::make_mut(&mut self.faces).insert(face);
        }
    }

    fn merge_faces(&mut self, faces: &Arc<BTreeSet<KnownFace>>) {
        if Arc::ptr_eq(&self.faces, faces) {
            return;
        }
        for face in faces.iter() {
            if !self.faces.contains(face) {
                Arc::make_mut(&mut self.faces).insert(face.clone());
            }
        }
    }

    fn issue_handle(
        &mut self,
        id: &str,
        key: &Random,
        stream_start: HandleHighWater,
    ) -> Result<()> {
        const PREFIX: &str = "vobj:";
        const HANDLE_TEXT_LEN: usize = PREFIX.len() + 64;
        let next = self
            .issued
            .0
            .checked_add(1)
            .ok_or_else(|| invalid("player object handles exhausted"))?;
        let mut text = String::with_capacity(HANDLE_TEXT_LEN);
        text.push_str(PREFIX);
        let index = self
            .issued
            .0
            .checked_sub(stream_start.0)
            .ok_or_else(|| invalid("handle precedes its stream"))?;
        // Two zero-padded halves spell the same 64 digits as one `{:02x}` per byte, in one call.
        let bytes = key.opaque_at(index);
        let (high, low) = bytes.split_at(16);
        let half = |digits: &[u8]| {
            <[u8; 16]>::try_from(digits)
                .map(u128::from_be_bytes)
                .map_err(invalid)
        };
        write!(text, "{:032x}{:032x}", half(high)?, half(low)?).map_err(invalid)?;
        let id = self
            .seen
            .get_key_value(id)
            .map_or_else(|| Arc::from(id), |(id, _)| Arc::clone(id));
        Arc::make_mut(&mut self.handles).insert(
            Arc::clone(&id),
            HandleEntry {
                value: Arc::from(text),
                index: HandlePeriod(self.issued.0),
            },
        );
        self.issued = HandleHighWater(next);
        Arc::make_mut(&mut self.located).insert(id);
        Ok(())
    }

    pub(super) fn forget_location(&mut self, id: &str) {
        if self.public_locations.contains_key(id) {
            Arc::make_mut(&mut self.public_locations).remove(id);
        }
        self.remove_located_handle(id);
    }

    fn remove_located_handle(&mut self, id: &str) {
        if self.located.contains(id) {
            Arc::make_mut(&mut self.located).remove(id);
        }
        if self.handles.contains_key(id) {
            Arc::make_mut(&mut self.handles).remove(id);
        }
    }
}

impl Game {
    /// A speculative opponent learns its own hand, evolution deck and public cards on a new
    /// stream. An older link must still expire even if its private card is dealt again.
    pub(super) fn rebuild_speculative_knowledge(&mut self, viewer: Viewer) -> Result<()> {
        let opponent = match viewer {
            Viewer::P1 => Seat::P2,
            Viewer::P2 => Seat::P1,
        };
        let mut located = Vec::new();
        let mut public_locations = BTreeMap::new();
        for object in self.state.objects.values() {
            let privately_visible = object.controller == opponent.name()
                && matches!(object.zone.as_str(), "hand" | "evolve_deck");
            if privately_visible
                || (self.player_knows_object(viewer, &object.id)
                    && self.public_card_disclosure(&object.id)?)
            {
                located.push(object.id.clone());
                if object.zone == "deck" {
                    public_locations.insert(Arc::from(object.id.as_str()), object.generation);
                }
            }
        }
        let old = self.state.knowledge.ensure(opponent);
        *old = Knowledge {
            issued: old.issued,
            public_locations: Arc::new(public_locations),
            ..Knowledge::default()
        };
        self.learn_members(opponent.name(), &located, true)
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
                    .map(|(_, entry)| ObjectHandle(Arc::clone(&entry.value)))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(super) fn learn(&mut self, seat: &str, id: &str, located: bool) -> Result<()> {
        self.learn_members(seat, &[id], located)
    }

    pub(super) fn learn_members(
        &mut self,
        name: &str,
        ids: &[impl AsRef<str>],
        located: bool,
    ) -> Result<()> {
        let perspective = viewer(name)?;
        let seat = match perspective {
            Viewer::P1 => Seat::P1,
            Viewer::P2 => Seat::P2,
        };
        if let [id] = ids {
            let id = id.as_ref();
            if let Some(object) = self.state.objects.get(id) {
                if located {
                    self.location_position(perspective, id, object)?;
                }
                self.learn_ordered(seat, once(id), located)?;
            }
            return Ok(());
        }
        let mut members = ids
            .iter()
            .map(AsRef::as_ref)
            .filter_map(|id| Some((id, self.state.objects.get(id)?)))
            .map(|(id, object)| {
                located
                    .then(|| self.location_key(perspective, id, object))
                    .transpose()
                    .map(|key| (key, id))
            })
            .collect::<Result<Vec<_>>>()?;
        members.sort_by(|left, right| left.0.cmp(&right.0));
        self.learn_ordered(seat, members.into_iter().map(|(_, id)| id), located)
    }

    fn learn_ordered<'object_id>(
        &mut self,
        seat: Seat,
        ids: impl Iterator<Item = &'object_id str>,
        located: bool,
    ) -> Result<()> {
        let [first, second] = self
            .replay
            .deal
            .as_ref()
            .map_or_else(<[HandleHighWater; 2]>::default, |deal| deal.handles);
        let stream_start = match seat {
            Seat::P1 => first,
            Seat::P2 => second,
        };
        let mut key = None;
        let origin = self.replay.node.as_ref().unwrap_or(&self.node);
        for id in ids {
            let unknown = || invalid(format!("unknown object: {id}"));
            let slot = self.state.objects.slot(id).ok_or_else(unknown)?;
            let face =
                self.physical_face_ordinal(self.state.objects.at(slot).ok_or_else(unknown)?)?;
            let state = &mut *self.state;
            let object = state.objects.at(slot).ok_or_else(unknown)?;
            let knowledge = state.knowledge.ensure(seat);
            knowledge.remember(id, &object.card, face, &object.owner, origin);
            if located && !knowledge.knows_location(id) {
                let key = key.get_or_insert_with(|| {
                    let seat = seat.name();
                    let namespace = self.replay.handle_line.map_or_else(
                        || format!("player-object-handles/{seat}"),
                        |line| format!("player-object-handles/{seat}/branch/{line}"),
                    );
                    state.rng.fork(&namespace)
                });
                knowledge.issue_handle(id, key, stream_start)?;
            }
        }
        Ok(())
    }

    pub(super) fn begin_replay_node(&mut self, node: usize) {
        let label = Arc::<str>::from(format!("n{node}"));
        if self.replay.node.is_none() {
            for knowledge in self.state.knowledge.values_mut() {
                for memory in Arc::make_mut(&mut knowledge.seen).values_mut() {
                    memory.set_origin(&label);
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
        let state = &mut *self.state;
        for (seat, origin) in source.state.knowledge.iter() {
            let target = state.knowledge.ensure(seat);
            target.merge_faces(&origin.faces);
            for (id, memory) in origin.seen.iter() {
                if !state.objects.contains_key(id)
                    || target
                        .carried
                        .iter()
                        .any(|entry| entry.object() == Some(id))
                {
                    continue;
                }
                let from = if let Some(remembered) = target.seen.get(id) {
                    remembered.origin()
                } else {
                    Arc::make_mut(&mut target.seen).insert(Arc::clone(id), memory.clone());
                    memory.origin()
                };
                Arc::make_mut(&mut target.carried).push(CarriedCard::Card(CarriedMemory {
                    object: Arc::clone(id),
                    from,
                }));
            }
        }
    }

    fn location_position(
        &self,
        perspective: Viewer,
        id: &str,
        object: &Object,
    ) -> Result<Option<u64>> {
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
        Ok(position)
    }

    fn location_key(
        &self,
        perspective: Viewer,
        id: &str,
        object: &Object,
    ) -> Result<(String, Option<u64>, String)> {
        // Handle issuance uses the established order of the encoded visible fields.
        #[derive(Serialize)]
        struct VisibleCard<'object> {
            card: &'object str,
            controller: &'object str,
            face: Value,
            owner: &'object str,
        }
        let position = self.location_position(perspective, id, object)?;
        let visible = VisibleCard {
            card: &object.card,
            controller: &object.controller,
            face: self.information_source_for(object).state.legacy_face(),
            owner: &object.owner,
        };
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
                (value.value.as_ref() == handle.as_str()
                    && self.player_knows_object(perspective, id))
                .then_some(id.as_ref())
            })
            .ok_or_else(|| invalid("invalid player object handle"))
    }

    pub(in crate::game) fn published_knowledge(&self) -> PublishedKnowledge {
        PublishedKnowledge {
            seats: Seat::ALL.map(|seat| self.state.knowledge.at(seat).map(Knowledge::published)),
            events: self.player_events.published(),
        }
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
            let target_state = &mut *target.state;
            for (seat, branch) in self.state.knowledge.iter() {
                let knowledge = target_state.knowledge.ensure(seat);
                for entry in branch.carried.iter() {
                    let Some(id) = entry.object() else {
                        continue;
                    };
                    if let Some((id, memory)) = branch.seen.get_key_value(id)
                        && target_state.objects.contains_key(id)
                        && !knowledge
                            .carried
                            .iter()
                            .any(|saved| saved.object() == Some(id))
                    {
                        if !knowledge.seen.contains_key(id) {
                            Arc::make_mut(&mut knowledge.seen)
                                .insert(Arc::clone(id), memory.clone());
                        }
                        Arc::make_mut(&mut knowledge.carried).push(entry.clone());
                    }
                }
            }
        }
        for (seat, previous) in Seat::ALL.into_iter().zip(&published.seats) {
            let Some(previous) = previous else {
                continue;
            };
            let knowledge = target.state.knowledge.ensure(seat);
            knowledge.issued = knowledge.issued.max(previous.issued);
            knowledge.merge_faces(&previous.faces);
            let interrupted = knowledge
                .located
                .iter()
                .filter(|id| {
                    knowledge.handles.get(*id).is_none_or(|entry| {
                        entry.index.0 < previous.issued.0
                            && Some(entry) != previous.handles.get(*id)
                    })
                })
                .cloned()
                .collect::<Vec<_>>();
            for id in &interrupted {
                // Reissuing a handle does not change what the restored position discloses.
                knowledge.remove_located_handle(id);
            }
            target.learn_members(seat.name(), &interrupted, true)?;
        }
        target.player_events.restore(&published.events);
        // Keep the delivery counter from the live channels.
        target.player_notices = take(&mut self.player_notices);
        *self = target;
        Ok(())
    }
}
