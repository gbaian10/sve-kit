//! Location changes own handle issuance and revocation. Authority questions and events
//! retain physical references; only their viewer projections contain handle strings.

use super::object_table::{Locate, ObjectSlot, ObjectTable};
use super::player::observation::{seat, viewer, zone_positions_visible};
use super::player::{ObjectHandle, Viewer};
use super::player_state::Seat;
use super::tracked::Tracked;
use super::{Game, Object, State};
use crate::random::Random;
use crate::{Result, invalid};
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::sync::Arc;
use core::fmt;
use core::iter::once;
use core::mem::take;
use core::result;
use serde::de::Error as _;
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

/// A seat's memories by slot, with the table key each was filed under. Positions share the
/// whole list until one writes, and copying it only counts one reference per entry.
type Memories = Vec<Option<Arc<Memory>>>;
type Memory = (Arc<str>, SeenCard);
/// Where a seat can find each object, by slot; entries are shared like memories.
type Places = Vec<Option<Arc<Place>>>;

/// What one seat knows, indexed by the object's slot in the same state's object table: both are
/// copied and rolled back together, so a slot names the same object in either.
#[derive(Clone, Default)]
pub(super) struct Knowledge {
    seen: Arc<Memories>,
    faces: Arc<BTreeSet<KnownFace>>,
    places: Arc<Places>,
    #[expect(
        clippy::rc_buffer,
        reason = "Replay branches append to their own copy of the shared history."
    )]
    carried: Arc<Vec<CarriedCard>>,
    issued: HandleHighWater,
    // A save is read before its object table can name slots; `resolve` files it.
    saved: Option<Box<SavedKnowledge>>,
}

const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";

/// Where a seat can find one object, and the handle it uses for it.
#[derive(Clone, Debug)]
struct Place {
    id: Arc<str>,
    located: bool,
    handle: Option<HandleEntry>,
    public_location: Option<u64>,
}

impl Place {
    const fn is_empty(&self) -> bool {
        !self.located && self.handle.is_none() && self.public_location.is_none()
    }
}

/// The saved form, keyed and ordered by object identifier.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct SavedKnowledge {
    seen: BTreeMap<Arc<str>, SeenCard>,
    faces: Arc<BTreeSet<KnownFace>>,
    located: BTreeSet<Arc<str>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    public_locations: BTreeMap<Arc<str>, u64>,
    #[expect(
        clippy::rc_buffer,
        reason = "Shared with the knowledge it was read into or from."
    )]
    carried: Arc<Vec<CarriedCard>>,
    handles: BTreeMap<Arc<str>, HandleEntry>,
    issued: HandleHighWater,
}

impl Knowledge {
    fn saved_form(&self) -> SavedKnowledge {
        if let Some(saved) = &self.saved {
            return (**saved).clone();
        }
        let places = self.places.iter().flatten();
        SavedKnowledge {
            seen: self
                .seen
                .iter()
                .flatten()
                .map(|entry| (Arc::clone(&entry.0), entry.1.clone()))
                .collect(),
            faces: Arc::clone(&self.faces),
            located: places
                .clone()
                .filter(|place| place.located)
                .map(|place| Arc::clone(&place.id))
                .collect(),
            public_locations: places
                .clone()
                .filter_map(|place| Some((Arc::clone(&place.id), place.public_location?)))
                .collect(),
            carried: Arc::clone(&self.carried),
            handles: places
                .filter_map(|place| Some((Arc::clone(&place.id), place.handle.clone()?)))
                .collect(),
            issued: self.issued,
        }
    }

    /// Files a knowledge read from a save at the slots of its state's object table.
    fn resolve(&mut self, objects: &ObjectTable) -> Result<()> {
        let Some(saved) = self.saved.take() else {
            return Ok(());
        };
        let SavedKnowledge {
            seen,
            faces,
            located,
            public_locations,
            carried,
            handles,
            issued,
        } = *saved;
        self.faces = faces;
        self.carried = carried;
        self.issued = issued;
        let key = |id: &str| -> Result<(ObjectSlot, Arc<str>)> {
            let slot = objects
                .slot(id)
                .ok_or_else(|| invalid(format!("knowledge of an unknown object: {id}")))?;
            let key = objects
                .key_at(slot)
                .ok_or_else(|| invalid("unknown object slot"))?;
            Ok((slot, Arc::clone(key)))
        };
        for (id, memory) in seen {
            let (slot, key) = key(&id)?;
            if let Some(entry) = seen_at(&mut self.seen, slot) {
                *entry = Some(Arc::new((key, memory)));
            }
        }
        for id in located {
            let (slot, key) = key(&id)?;
            if let Some(place) = place_at(&mut self.places, slot, &key) {
                place.located = true;
            }
        }
        for (id, generation) in public_locations {
            let (slot, key) = key(&id)?;
            if let Some(place) = place_at(&mut self.places, slot, &key) {
                place.public_location = Some(generation);
            }
        }
        for (id, handle) in handles {
            let (slot, key) = key(&id)?;
            if let Some(place) = place_at(&mut self.places, slot, &key) {
                place.handle = Some(handle);
            }
        }
        Ok(())
    }
}

/// Reads a saved state, then files each seat's knowledge at the slots of its object table.
pub(super) fn deserialize_state<'de, D>(deserializer: D) -> result::Result<Tracked<State>, D::Error>
where
    D: Deserializer<'de>,
{
    let mut state = State::deserialize(deserializer)?;
    for (_, known) in state.knowledge.iter_mut() {
        known.resolve(&state.objects).map_err(D::Error::custom)?;
    }
    Ok(Tracked::new(state))
}

/// The memory at `slot`, the list grown to hold it.
fn seen_at(seen: &mut Arc<Memories>, slot: ObjectSlot) -> Option<&mut Option<Arc<Memory>>> {
    let seen = Arc::make_mut(seen);
    if seen.len() <= slot.index() {
        seen.resize_with(slot.index().saturating_add(1), || None);
    }
    seen.get_mut(slot.index())
}

/// The place of `id` at `slot`, created empty and the list grown when needed.
fn place_at<'place>(
    places: &'place mut Arc<Places>,
    slot: ObjectSlot,
    id: &Arc<str>,
) -> Option<&'place mut Place> {
    let places = Arc::make_mut(places);
    if places.len() <= slot.index() {
        places.resize_with(slot.index().saturating_add(1), || None);
    }
    Some(Arc::make_mut(
        places.get_mut(slot.index())?.get_or_insert_with(|| {
            Arc::new(Place {
                id: Arc::clone(id),
                located: false,
                handle: None,
                public_location: None,
            })
        }),
    ))
}

impl fmt::Debug for Knowledge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let saved = self.saved_form();
        f.debug_struct("Knowledge")
            .field("seen", &saved.seen)
            .field("faces", &saved.faces)
            .field("located", &saved.located)
            .field("public_locations", &saved.public_locations)
            .field("carried", &saved.carried)
            .field("handles", &saved.handles)
            .field("issued", &saved.issued)
            .finish()
    }
}

impl Serialize for Knowledge {
    fn serialize<S>(&self, serializer: S) -> result::Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        self.saved_form().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Knowledge {
    fn deserialize<D>(deserializer: D) -> result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let saved = SavedKnowledge::deserialize(deserializer)?;
        Ok(Self {
            saved: Some(Box::new(saved)),
            ..Self::default()
        })
    }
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

#[derive(Clone, Default)]
struct PublishedSeat {
    issued: HandleHighWater,
    places: Arc<Places>,
    faces: Arc<BTreeSet<KnownFace>>,
}

// Print handles by identifier, as the seat's knowledge does, not in slot order.
impl fmt::Debug for PublishedSeat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let handles = self
            .places
            .iter()
            .flatten()
            .filter_map(|place| Some((&*place.id, place.handle.as_ref()?)))
            .collect::<BTreeMap<_, _>>();
        f.debug_struct("PublishedSeat")
            .field("issued", &self.issued)
            .field("handles", &handles)
            .field("faces", &self.faces)
            .finish()
    }
}

impl PublishedSeat {
    /// The handle published for the object at `slot`, if that slot still names `id`.
    fn handle(&self, slot: ObjectSlot, id: &str) -> Option<&HandleEntry> {
        // Another state can lay out the same identifiers at other slots.
        self.places
            .get(slot.index())
            .and_then(Option::as_ref)
            .filter(|place| *place.id == *id)
            .or_else(|| self.places.iter().flatten().find(|place| *place.id == *id))?
            .handle
            .as_ref()
    }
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
            places: Arc::clone(&self.places),
            faces: Arc::clone(&self.faces),
        }
    }

    pub(super) fn faces(&self) -> impl Iterator<Item = &KnownFace> {
        self.faces.iter()
    }

    pub(super) fn projection(&self) -> (Value, Value) {
        let saved = self.saved_form();
        (
            json!({
                "identifiable": saved.seen.keys().collect::<Vec<_>>(),
                "located": saved.located,
                "carried": saved.carried,
            }),
            Value::Array(saved.seen.values().map(SeenCard::projection).collect()),
        )
    }

    fn place(&self, objects: &ObjectTable, object: impl Locate) -> Option<&Place> {
        let slot = object.slot(objects).ok()?;
        self.places.get(slot.index())?.as_deref()
    }

    pub(super) fn remembers(&self, objects: &ObjectTable, object: impl Locate) -> bool {
        object
            .slot(objects)
            .ok()
            .and_then(|slot| self.seen.get(slot.index()))
            .is_some_and(Option::is_some)
    }

    pub(super) fn knows_location(&self, objects: &ObjectTable, object: impl Locate) -> bool {
        self.place(objects, object)
            .is_some_and(|place| place.located)
    }

    pub(super) fn knows_public_location(
        &self,
        objects: &ObjectTable,
        object: impl Locate,
        generation: u64,
    ) -> bool {
        self.place(objects, object)
            .is_some_and(|place| place.public_location == Some(generation))
    }

    pub(super) fn record_public_location(
        &mut self,
        objects: &ObjectTable,
        object: impl Locate,
        generation: u64,
    ) {
        let Ok(slot) = object.slot(objects) else {
            return;
        };
        if self
            .places
            .get(slot.index())
            .and_then(Option::as_ref)
            .is_some_and(|place| place.located && place.public_location != Some(generation))
            && let Some(Some(place)) = Arc::make_mut(&mut self.places).get_mut(slot.index())
        {
            Arc::make_mut(place).public_location = Some(generation);
        }
    }

    pub(super) const fn issuance_high_water(&self) -> HandleHighWater {
        self.issued
    }

    pub(super) fn identity_period(
        &self,
        objects: &ObjectTable,
        object: impl Locate,
    ) -> Option<HandlePeriod> {
        self.place(objects, object)?
            .handle
            .as_ref()
            .map(|entry| entry.index)
    }

    pub(super) fn handle(
        &self,
        objects: &ObjectTable,
        object: impl Locate,
    ) -> Option<ObjectHandle> {
        self.place(objects, object)?
            .handle
            .as_ref()
            .map(|entry| ObjectHandle(Arc::clone(&entry.value)))
    }

    fn remember(
        &mut self,
        slot: ObjectSlot,
        id: &Arc<str>,
        card: &str,
        face: u64,
        owner: &str,
        origin: &Arc<str>,
    ) {
        let (card, owner) = match self.seen.get(slot.index()).and_then(Option::as_deref) {
            Some((_, SeenCard::Card(memory)))
                if *memory.card == *card && *memory.owner == *owner =>
            {
                (Arc::clone(&memory.card), Arc::clone(&memory.owner))
            }
            Some(_) => (Arc::from(card), Arc::from(owner)),
            None => {
                let (card, owner) = (Arc::<str>::from(card), Arc::<str>::from(owner));
                if let Some(entry) = seen_at(&mut self.seen, slot) {
                    *entry = Some(Arc::new((
                        Arc::clone(id),
                        SeenCard::Card(CardMemory {
                            card: Arc::clone(&card),
                            from: Arc::clone(origin),
                            id: Arc::clone(id),
                            owner: Arc::clone(&owner),
                        }),
                    )));
                }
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
        slot: ObjectSlot,
        id: &Arc<str>,
        key: &mut Random,
        stream_start: HandleHighWater,
    ) -> Result<()> {
        const PREFIX: &[u8] = b"vobj:";
        const HANDLE_TEXT_LEN: usize = PREFIX.len() + 64;
        let next = self
            .issued
            .0
            .checked_add(1)
            .ok_or_else(|| invalid("player object handles exhausted"))?;
        let index = self
            .issued
            .0
            .checked_sub(stream_start.0)
            .ok_or_else(|| invalid("handle precedes its stream"))?;
        // Encode directly into a stack buffer before putting the handle in shared storage.
        let mut bytes = [0; HANDLE_TEXT_LEN];
        let (prefix, hex) = bytes.split_at_mut(PREFIX.len());
        prefix.copy_from_slice(PREFIX);
        for (digits, byte) in hex
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(key.opaque_at(index))
        {
            *digits = [
                HEX_DIGITS[usize::from(byte >> 4_u8)],
                HEX_DIGITS[usize::from(byte & 0x0f_u8)],
            ];
        }
        let text = str::from_utf8(&bytes).map_err(invalid)?;
        let place = place_at(&mut self.places, slot, id)
            .ok_or_else(|| invalid("object slot out of range"))?;
        place.handle = Some(HandleEntry {
            value: Arc::from(text),
            index: HandlePeriod(self.issued.0),
        });
        place.located = true;
        self.issued = HandleHighWater(next);
        Ok(())
    }

    pub(super) fn forget_location(&mut self, objects: &ObjectTable, object: impl Locate) {
        let Ok(slot) = object.slot(objects) else {
            return;
        };
        if self.places.get(slot.index()).is_some_and(Option::is_some)
            && let Some(place) = Arc::make_mut(&mut self.places).get_mut(slot.index())
        {
            *place = None;
        }
    }

    fn remove_located_handle(&mut self, slot: ObjectSlot) {
        let Some(Some(place)) = self.places.get(slot.index()) else {
            return;
        };
        if !place.located && place.handle.is_none() {
            return;
        }
        if let Some(entry) = Arc::make_mut(&mut self.places).get_mut(slot.index()) {
            if let Some(cleared) = entry.as_mut().map(Arc::make_mut) {
                cleared.located = false;
                cleared.handle = None;
            }
            if entry.as_deref().is_some_and(Place::is_empty) {
                *entry = None;
            }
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
        let mut public_locations = Vec::new();
        for object in self.state.objects.values() {
            let privately_visible = object.controller == opponent.name()
                && matches!(object.zone.as_str(), "hand" | "evolve_deck");
            if privately_visible
                || (self.player_knows_object(viewer, &object.id)
                    && self.public_card_disclosure(&object.id)?)
            {
                located.push(object.id.clone());
                if object.zone == "deck" {
                    public_locations.push((object.id.clone(), object.generation));
                }
            }
        }
        let state = &mut *self.state;
        let old = state.knowledge.ensure(opponent);
        let mut fresh = Knowledge {
            issued: old.issued,
            ..Knowledge::default()
        };
        for (id, generation) in public_locations {
            // A restored object's embedded ID can differ from its table key; no lookup finds it.
            if let Some(slot) = state.objects.slot(&id)
                && let Some(key) = state.objects.key_at(slot)
                && let Some(place) = place_at(&mut fresh.places, slot, key)
            {
                place.public_location = Some(generation);
            }
        }
        *old = fresh;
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
                    .places
                    .iter()
                    .enumerate()
                    .filter_map(|(index, place)| Some((index, place.as_ref()?.handle.as_ref()?)))
                    .filter(|&(index, _)| {
                        self.player_knows_slot(perspective, ObjectSlot::at(index))
                    })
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
            if let Some(slot) = self.state.objects.slot(id)
                && let Some(object) = self.state.objects.at(slot)
            {
                if located {
                    self.location_position(perspective, id, object)?;
                }
                self.learn_ordered(seat, once(slot), located)?;
            }
            return Ok(());
        }
        let members = ids.iter().map(AsRef::as_ref).filter_map(|id| {
            let slot = self.state.objects.slot(id)?;
            Some((slot, id, self.state.objects.at(slot)?))
        });
        let order = if located {
            self.location_order(perspective, members)?
        } else {
            members.map(|(slot, _, _)| slot).collect()
        };
        self.learn_ordered(seat, order.into_iter(), located)
    }

    fn learn_ordered(
        &mut self,
        seat: Seat,
        slots: impl Iterator<Item = ObjectSlot>,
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
        for slot in slots {
            let unknown = || invalid("unknown object slot");
            let face =
                self.physical_face_ordinal(self.state.objects.at(slot).ok_or_else(unknown)?)?;
            let state = &mut *self.state;
            let object = state.objects.at(slot).ok_or_else(unknown)?;
            let object_key = state.objects.key_at(slot).ok_or_else(unknown)?;
            let knowledge = state.knowledge.ensure(seat);
            knowledge.remember(slot, object_key, &object.card, face, &object.owner, origin);
            if located && !knowledge.knows_location(&state.objects, slot) {
                let key = key.get_or_insert_with(|| {
                    let seat = seat.name();
                    let namespace = self.replay.handle_line.map_or_else(
                        || format!("player-object-handles/{seat}"),
                        |line| format!("player-object-handles/{seat}/branch/{line}"),
                    );
                    state.rng.fork(&namespace)
                });
                knowledge.issue_handle(slot, object_key, key, stream_start)?;
            }
        }
        Ok(())
    }

    pub(super) fn begin_replay_node(&mut self, node: usize) {
        let label = Arc::<str>::from(format!("n{node}"));
        if self.replay.node.is_none() {
            for knowledge in self.state.knowledge.values_mut() {
                for entry in Arc::make_mut(&mut knowledge.seen).iter_mut().flatten() {
                    Arc::make_mut(entry).1.set_origin(&label);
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
            // Visit in identifier order, as the carried history records them.
            let mut memories = origin
                .seen
                .iter()
                .flatten()
                .map(|entry| (&entry.0, &entry.1))
                .collect::<Vec<_>>();
            memories.sort_unstable_by_key(|(id, _)| *id);
            for (id, memory) in memories {
                let Some(slot) = state.objects.slot(id) else {
                    continue;
                };
                if target
                    .carried
                    .iter()
                    .any(|entry| entry.object() == Some(id))
                {
                    continue;
                }
                let from = if let Some((_, remembered)) =
                    target.seen.get(slot.index()).and_then(Option::as_deref)
                {
                    remembered.origin()
                } else {
                    let key = state
                        .objects
                        .key_at(slot)
                        .map_or_else(|| Arc::clone(id), Arc::clone);
                    if let Some(entry) = seen_at(&mut target.seen, slot) {
                        *entry = Some(Arc::new((key, memory.clone())));
                    }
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

    /// Handle issuance order: by `controller/zone`, then visible position, then the encoded
    /// visible fields. Only objects tied on the place pay for the encoding.
    fn location_order<'game>(
        &'game self,
        perspective: Viewer,
        members: impl Iterator<Item = (ObjectSlot, &'game str, &'game Object)>,
    ) -> Result<Vec<ObjectSlot>> {
        struct Member<'game> {
            slot: ObjectSlot,
            object: &'game Object,
            position: Option<u64>,
            visible: Option<String>,
        }
        fn place(member: &Member<'_>) -> impl Iterator<Item = u8> {
            let object = member.object;
            object
                .controller
                .bytes()
                .chain(once(b'/'))
                .chain(object.zone.bytes())
        }
        let same_place = |left: &Member<'_>, right: &Member<'_>| {
            left.position == right.position && place(left).eq(place(right))
        };
        let mut members = members
            .map(|(slot, id, object)| {
                Ok(Member {
                    slot,
                    object,
                    position: self.location_position(perspective, id, object)?,
                    visible: None,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        members.sort_by(|left, right| {
            place(left)
                .cmp(place(right))
                .then(left.position.cmp(&right.position))
        });
        for tied in members.chunk_by_mut(same_place) {
            if tied.len() > 1 {
                for member in tied.iter_mut() {
                    member.visible = Some(self.visible_card_key(member.object)?);
                }
                tied.sort_by(|left, right| left.visible.cmp(&right.visible));
            }
        }
        Ok(members.into_iter().map(|member| member.slot).collect())
    }

    fn visible_card_key(&self, object: &Object) -> Result<String> {
        // Handle issuance uses the established order of the encoded visible fields.
        #[derive(Serialize)]
        struct VisibleCard<'object> {
            card: &'object str,
            controller: &'object str,
            face: Value,
            owner: &'object str,
        }
        let visible = VisibleCard {
            card: &object.card,
            controller: &object.controller,
            face: self.information_source_for(object).state.legacy_face(),
            owner: &object.owner,
        };
        serde_json::to_string(&visible).map_err(invalid)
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
        // A restored save can repeat a handle. Slots follow creation order, so the least
        // identifier wins and the answer does not depend on when each object was created.
        knowledge
            .places
            .iter()
            .enumerate()
            .filter_map(|(index, place)| {
                let place = place.as_ref()?;
                let slot = ObjectSlot::at(index);
                (place.handle.as_ref()?.value.as_ref() == handle.as_str()
                    && self.player_knows_slot(perspective, slot))
                .then(|| self.state.objects.id_at(slot))
                .flatten()
            })
            .min()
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
        target.raise_ir_epoch(self.state.ir_epoch.value());
        target.replay.clone_from(&self.replay);
        if self.replay.handle_line.is_some() {
            let target_state = &mut *target.state;
            for (seat, branch) in self.state.knowledge.iter() {
                let knowledge = target_state.knowledge.ensure(seat);
                for entry in branch.carried.iter() {
                    let Some(id) = entry.object() else {
                        continue;
                    };
                    let memory = self
                        .state
                        .objects
                        .slot(id)
                        .and_then(|slot| branch.seen.get(slot.index())?.as_deref());
                    if let Some((_, memory)) = memory
                        && let Some(slot) = target_state.objects.slot(id)
                        && !knowledge
                            .carried
                            .iter()
                            .any(|saved| saved.object() == Some(id))
                    {
                        if knowledge.seen.get(slot.index()).is_none_or(Option::is_none) {
                            let key = target_state
                                .objects
                                .key_at(slot)
                                .ok_or_else(|| invalid("unknown object slot"))?;
                            if let Some(filed) = seen_at(&mut knowledge.seen, slot) {
                                *filed = Some(Arc::new((Arc::clone(key), memory.clone())));
                            }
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
            let target_state = &mut *target.state;
            let knowledge = target_state.knowledge.ensure(seat);
            knowledge.issued = knowledge.issued.max(previous.issued);
            knowledge.merge_faces(&previous.faces);
            let mut interrupted = knowledge
                .places
                .iter()
                .enumerate()
                .filter_map(|(index, place)| {
                    let place = place.as_ref().filter(|place| place.located)?;
                    let slot = ObjectSlot::at(index);
                    place
                        .handle
                        .as_ref()
                        .is_none_or(|entry| {
                            entry.index.0 < previous.issued.0
                                && Some(entry) != previous.handle(slot, &place.id)
                        })
                        .then(|| (Arc::clone(&place.id), slot))
                })
                .collect::<Vec<_>>();
            // Issuance keeps input order among equal location keys, so relearn by identifier.
            interrupted.sort_unstable_by(|(left, _), (right, _)| left.cmp(right));
            for &(_, slot) in &interrupted {
                // Reissuing a handle does not change what the restored position discloses.
                knowledge.remove_located_handle(slot);
            }
            let interrupted = interrupted
                .into_iter()
                .map(|(id, _)| id)
                .collect::<Vec<_>>();
            target.learn_members(seat.name(), &interrupted, true)?;
        }
        target.player_events.restore(&published.events);
        // Keep the delivery counter from the live channels.
        target.player_notices = take(&mut self.player_notices);
        *self = target;
        Ok(())
    }
}
