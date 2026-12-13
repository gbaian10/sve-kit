//! Physical slots shared by snapshots, and the two IR numbering scopes over them.

use super::{Object, Result, invalid};
#[cfg(feature = "bench-probes")]
use crate::bench_probes::wrote_slot;
use crate::catalog::{AdmissionRevision, RuntimeCards};
use crate::ir::ObjectId;
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
#[cfg(feature = "bench-probes")]
use core::ptr::from_ref;
use core::{fmt, iter, ops::Deref, result};
use foldhash::fast::RandomState;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::HashMap;
use std::sync::OnceLock;

// One bit per page entry.
type Mask = u8;
#[expect(
    clippy::as_conversions,
    reason = "A page holds as many entries as its masks have bits."
)]
const PAGE_SIZE: usize = Mask::BITS as usize;
type Entry = (Arc<str>, Object);

/// Keeps one object as it was before a movement writes its slot.
#[derive(Clone)]
pub(super) struct ObjectSnapshot(Arc<Entry>);

impl Deref for ObjectSnapshot {
    type Target = Object;

    fn deref(&self) -> &Object {
        &self.0.1
    }
}

// Speculative writes usually touch a single object in each copied page.
#[derive(Clone)]
struct Page {
    entries: Vec<Arc<Entry>>,
    proof: OnceLock<PageProof>,
}

/// The entries of one page that the admission scans still have to check.
#[derive(Clone, Copy)]
struct PageProof {
    revision: AdmissionRevision,
    sources: Mask,
    fixtures: Mask,
}

impl Page {
    fn proof(&self, definitions: &RuntimeCards) -> PageProof {
        let proof = *self.proof.get_or_init(|| self.prove(definitions));
        if proof.revision == definitions.revision() {
            proof
        } else {
            self.prove(definitions)
        }
    }

    fn prove(&self, definitions: &RuntimeCards) -> PageProof {
        let mut proof = PageProof {
            revision: definitions.revision(),
            sources: 0,
            fixtures: 0,
        };
        let mut bit: Mask = 1;
        for (key, object) in self.entries.iter().map(AsRef::as_ref) {
            if !object.has_admitted_front_face(definitions) {
                proof.sources |= bit;
            }
            // A restored object's embedded ID can resolve to a different entry during validation.
            if key.as_ref() != object.id || object.carries_fixture_state() {
                proof.fixtures |= bit;
            }
            bit = bit.wrapping_shl(1);
        }
        proof
    }

    fn entries_in(&self, mut mask: Mask) -> impl Iterator<Item = &Object> {
        iter::from_fn(move || {
            if mask == 0 {
                return None;
            }
            let index = usize::try_from(mask.trailing_zeros()).ok()?;
            mask &= mask.wrapping_sub(1);
            self.entries.get(index).map(|entry| &entry.1)
        })
    }
}

/// An object's place in its table, kept by later states and forks of that table. It is never
/// saved, and a rollback can give a slot to a different new object.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct ObjectSlot(usize);

impl ObjectSlot {
    pub(super) const fn index(self) -> usize {
        self.0
    }

    pub(super) const fn at(index: usize) -> Self {
        Self(index)
    }
}

/// Names one object of a table: an identifier from outside the rules, or a slot found earlier.
pub(super) trait Locate: Copy {
    fn slot(self, objects: &ObjectTable) -> Result<ObjectSlot>;
}

impl<T: AsRef<str> + ?Sized> Locate for &T {
    fn slot(self, objects: &ObjectTable) -> Result<ObjectSlot> {
        let id = self.as_ref();
        objects
            .slot(id)
            .ok_or_else(|| invalid(format!("unknown object: {id}")))
    }
}

impl Locate for ObjectSlot {
    fn slot(self, _: &ObjectTable) -> Result<ObjectSlot> {
        Ok(self)
    }
}

#[derive(Clone, Debug)]
struct ObjectKey {
    id: Arc<str>,
    slot: ObjectSlot,
}

#[derive(Clone, Debug, Default)]
pub(super) struct ObjectOrder {
    keys: Vec<ObjectKey>,
}

impl ObjectOrder {
    fn search(&self, id: &str) -> result::Result<usize, usize> {
        self.keys.binary_search_by(|key| key.id.as_ref().cmp(id))
    }

    fn key(&self, number: u64) -> Option<&ObjectKey> {
        let index = usize::try_from(number.checked_sub(1)?).ok()?;
        self.keys.get(index)
    }

    fn number(&self, id: &str) -> Option<ObjectId> {
        let index = self.search(id).ok()?;
        u64::try_from(index).ok()?.checked_add(1).map(ObjectId)
    }
}

#[derive(Clone, Default)]
pub(super) struct ObjectTable {
    #[expect(
        clippy::rc_buffer,
        reason = "The page directory grows when slots are appended."
    )]
    pages: Arc<Vec<Arc<Page>>>,
    order: Arc<ObjectOrder>,
    // Profiling showed that hashing these short IDs was a significant lookup cost.
    // The sorted object order keeps iteration and output independent of the hash seed.
    slots_by_id: Arc<HashMap<Arc<str>, ObjectSlot, RandomState>>,
    ex_and_equipment: OnceLock<Option<Arc<[ObjectSlot]>>>,
}

#[expect(
    clippy::integer_division,
    reason = "Slots are partitioned into fixed-size pages."
)]
impl ObjectTable {
    pub(super) fn insert(&mut self, object: Object) -> bool {
        self.insert_key(object.id.clone(), object)
    }

    fn insert_key(&mut self, id: String, object: Object) -> bool {
        let Err(index) = self.order.search(&id) else {
            return false;
        };
        drop(self.ex_and_equipment.take());
        let id: Arc<str> = Arc::from(id);
        let slot = ObjectSlot(self.order.keys.len());
        Arc::make_mut(&mut self.slots_by_id).insert(Arc::clone(&id), slot);
        Arc::make_mut(&mut self.order).keys.insert(
            index,
            ObjectKey {
                id: Arc::clone(&id),
                slot,
            },
        );
        // Void objects retain their identities. A rollback restores the table and its index together.
        #[cfg(feature = "bench-probes")]
        wrote_slot(from_ref(&*self).addr(), slot.0);
        let entry = Arc::new((id, object));
        let pages = Arc::make_mut(&mut self.pages);
        if let Some(page) = pages
            .last_mut()
            .filter(|page| page.entries.len() < PAGE_SIZE)
        {
            let page = Arc::make_mut(page);
            page.proof = OnceLock::new();
            page.entries.push(entry);
        } else {
            let mut entries = Vec::with_capacity(PAGE_SIZE);
            entries.push(entry);
            pages.push(Arc::new(Page {
                entries,
                proof: OnceLock::new(),
            }));
        }
        true
    }

    pub(super) fn allocate_id(&self, next: &mut u64) -> Result<String> {
        loop {
            let id = format!("new-{next}");
            if !self.contains_key(&id) {
                *next = next.saturating_add(1);
                return Ok(id);
            }
            *next = next
                .checked_add(1)
                .ok_or_else(|| invalid("physical object identities exhausted"))?;
        }
    }

    pub(super) fn slot(&self, id: &str) -> Option<ObjectSlot> {
        self.slots_by_id.get(id).copied()
    }

    pub(super) fn contains_key(&self, id: &str) -> bool {
        self.slot(id).is_some()
    }

    pub(super) fn get(&self, id: &str) -> Option<&Object> {
        self.at(self.slot(id)?)
    }

    pub(super) fn at(&self, slot: ObjectSlot) -> Option<&Object> {
        self.entry(slot).map(|(_, object)| object)
    }

    pub(super) fn snapshot(&self, slot: ObjectSlot) -> Option<ObjectSnapshot> {
        self.shared_entry(slot)
            .map(|entry| ObjectSnapshot(Arc::clone(entry)))
    }

    /// Saved fixtures can carry an embedded object ID different from the table key.
    pub(super) fn id_at(&self, slot: ObjectSlot) -> Option<&str> {
        self.key_at(slot).map(AsRef::as_ref)
    }

    pub(super) fn key_at(&self, slot: ObjectSlot) -> Option<&Arc<str>> {
        self.entry(slot).map(|(id, _)| id)
    }

    pub(super) fn get_mut(&mut self, id: &str) -> Option<&mut Object> {
        self.object_at_mut(self.slot(id)?)
    }

    fn entry(&self, slot: ObjectSlot) -> Option<&Entry> {
        self.shared_entry(slot).map(Arc::as_ref)
    }

    fn shared_entry(&self, slot: ObjectSlot) -> Option<&Arc<Entry>> {
        self.pages
            .get(slot.0 / PAGE_SIZE)?
            .entries
            .get(slot.0 % PAGE_SIZE)
    }

    /// Replaces the object at `slot` with what `replace` builds from it. Unlike `object_at_mut`, a
    /// shared entry is not copied first, so a replacement that drops most fields skips the copy.
    pub(super) fn replace_at(
        &mut self,
        slot: ObjectSlot,
        replace: impl FnOnce(&Object) -> Object,
    ) -> Option<()> {
        drop(self.ex_and_equipment.take());
        #[cfg(feature = "bench-probes")]
        let table = from_ref(&*self).addr();
        let page = Arc::make_mut(Arc::make_mut(&mut self.pages).get_mut(slot.0 / PAGE_SIZE)?);
        page.proof = OnceLock::new();
        let entry = page.entries.get_mut(slot.0 % PAGE_SIZE)?;
        let object = replace(&entry.1);
        if let Some((_, old)) = Arc::get_mut(entry) {
            *old = object;
        } else {
            *entry = Arc::new((Arc::clone(&entry.0), object));
        }
        #[cfg(feature = "bench-probes")]
        wrote_slot(table, slot.0);
        Some(())
    }

    fn object_at_mut(&mut self, slot: ObjectSlot) -> Option<&mut Object> {
        drop(self.ex_and_equipment.take());
        #[cfg(feature = "bench-probes")]
        let table = from_ref(&*self).addr();
        let page = Arc::make_mut(Arc::make_mut(&mut self.pages).get_mut(slot.0 / PAGE_SIZE)?);
        page.proof = OnceLock::new();
        let entry = page.entries.get_mut(slot.0 % PAGE_SIZE)?;
        let (_, object) = Arc::make_mut(entry);
        #[cfg(feature = "bench-probes")]
        wrote_slot(table, slot.0);
        Some(object)
    }

    fn resolve(&self, id: &Arc<str>, slot: Option<ObjectSlot>) -> Option<&Object> {
        // Older scopes can outlive rollback, and restored saves can lay out the same IDs differently.
        slot.and_then(|slot| self.entry(slot))
            .filter(|(key, _)| Arc::ptr_eq(key, id) || key == id)
            .map(|(_, object)| object)
            .or_else(|| self.get(id))
    }

    pub(super) fn keys(&self) -> impl Iterator<Item = &str> {
        self.order.keys.iter().map(|key| key.id.as_ref())
    }

    pub(super) fn values(&self) -> impl Iterator<Item = &Object> {
        self.iter().map(|(_, object)| object)
    }

    /// Objects whose printed abilities need more than their admitted front face, in slot order.
    pub(super) fn unproven_sources<'table>(
        &'table self,
        definitions: &'table RuntimeCards,
    ) -> impl Iterator<Item = &'table Object> {
        self.pages
            .iter()
            .flat_map(|page| page.entries_in(page.proof(definitions).sources))
    }

    /// Objects whose links or fixture keywords still need validation, in slot order.
    pub(super) fn unproven_fixtures<'table>(
        &'table self,
        definitions: &'table RuntimeCards,
    ) -> impl Iterator<Item = &'table Object> {
        self.pages
            .iter()
            .flat_map(|page| page.entries_in(page.proof(definitions).fixtures))
    }

    /// Drops page proofs made for other admitted printings. Scans stay correct with them, but
    /// would prove such a page again on every call instead of keeping the new proof.
    pub(super) fn forget_proofs_except(&mut self, revision: AdmissionRevision) {
        let stale = |page: &Page| {
            page.proof
                .get()
                .is_some_and(|proof| proof.revision != revision)
        };
        if !self.pages.iter().any(|page| stale(page)) {
            return;
        }
        for page in Arc::make_mut(&mut self.pages) {
            if stale(page) {
                Arc::make_mut(page).proof = OnceLock::new();
            }
        }
    }

    pub(super) fn ex_and_equipment(&self) -> impl Iterator<Item = Result<ObjectSlot>> {
        // Use the objects' zones in key order, even while seat zone lists are being updated.
        self.ex_and_equipment
            .get_or_init(|| {
                let slots: Vec<_> = self
                    .order
                    .keys
                    .iter()
                    .filter_map(|key| {
                        let (_, object) = self.entry(key.slot)?;
                        matches!(object.zone.as_str(), "ex" | "equipment").then_some(key.slot)
                    })
                    .collect();
                (!slots.is_empty()).then(|| slots.into())
            })
            .iter()
            .flat_map(|slots| slots.iter())
            .filter_map(|&slot| {
                let (key, object) = self.entry(slot)?;
                // Providers are found by their embedded IDs, which a restored save can point at
                // another entry or at none.
                Some(if **key == *object.id {
                    Ok(slot)
                } else {
                    object.id.slot(self)
                })
            })
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (&str, &Object)> {
        self.iter_slots().map(|(_, id, object)| (id, object))
    }

    pub(super) fn iter_slots(&self) -> impl Iterator<Item = (ObjectSlot, &str, &Object)> {
        self.order.keys.iter().filter_map(|key| {
            let (id, object) = self.entry(key.slot)?;
            Some((key.slot, id.as_ref(), object))
        })
    }

    pub(super) fn update_where(
        &mut self,
        select: impl Fn(&Object) -> bool,
        mut visit: impl FnMut(&mut Object),
    ) {
        let order = self.order();
        for key in &order.keys {
            if self
                .entry(key.slot)
                .is_some_and(|(_, object)| select(object))
                && let Some(object) = self.object_at_mut(key.slot)
            {
                visit(object);
            }
        }
    }

    pub(super) fn order(&self) -> Arc<ObjectOrder> {
        Arc::clone(&self.order)
    }
}

impl fmt::Debug for ObjectTable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

impl Serialize for ObjectTable {
    fn serialize<S>(&self, serializer: S) -> result::Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.collect_map(self.iter())
    }
}

impl<'de> Deserialize<'de> for ObjectTable {
    fn deserialize<D>(deserializer: D) -> result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let objects = BTreeMap::<String, Object>::deserialize(deserializer)?;
        let mut table = Self::default();
        for (id, object) in objects {
            table.insert_key(id, object);
        }
        Ok(table)
    }
}

#[derive(Clone, Debug, Default)]
struct NumberIndex {
    by_id: BTreeMap<Arc<str>, u64>,
    by_number: BTreeMap<u64, (Arc<str>, Option<ObjectSlot>)>,
    numbered_slots: usize,
}

#[derive(Clone, Default)]
pub(super) struct ObjectNumbers(Arc<NumberIndex>);

impl ObjectNumbers {
    /// Whether every slot already has its number, after the same checks `assign` makes.
    pub(super) fn numbered(&self, objects: &ObjectTable, next: u64) -> Result<bool> {
        if self.0.by_id.len() != self.0.by_number.len()
            || self
                .0
                .by_number
                .last_key_value()
                .is_some_and(|(&number, _)| number >= next)
        {
            return Err(invalid("typed object identity was reused"));
        }
        Ok(self.0.numbered_slots == objects.order.keys.len())
    }

    pub(super) fn assign(&mut self, objects: &ObjectTable, next: &mut u64) -> Result<()> {
        if self.numbered(objects, *next)? {
            return Ok(());
        }
        let slots = objects.order.keys.len();
        let index = Arc::make_mut(&mut self.0);
        let mut pending = objects
            .pages
            .iter()
            .flat_map(|page| page.entries.iter().map(Arc::as_ref))
            .enumerate()
            .skip(index.numbered_slots)
            .filter(|(_, (id, _))| !index.by_id.contains_key(id))
            .collect::<Vec<_>>();
        pending.sort_unstable_by(|(_, (left, _)), (_, (right, _))| left.cmp(right));
        let end = u64::try_from(pending.len())
            .ok()
            .and_then(|count| next.checked_add(count))
            .ok_or_else(|| invalid("IR object identities exhausted"))?;
        for (number, (slot, (id, _))) in (*next..end).zip(pending) {
            index.by_id.insert(Arc::clone(id), number);
            index
                .by_number
                .insert(number, (Arc::clone(id), Some(ObjectSlot(slot))));
        }
        *next = end;
        index.numbered_slots = slots;
        Ok(())
    }

    pub(super) fn id(&self, number: u64) -> Option<&str> {
        self.0.by_number.get(&number).map(|(id, _)| id.as_ref())
    }

    pub(super) fn get(&self, id: &str) -> Option<&u64> {
        self.0.by_id.get(id)
    }

    pub(super) fn object<'game>(
        &self,
        objects: &'game ObjectTable,
        number: u64,
    ) -> Option<&'game Object> {
        let (id, slot) = self.0.by_number.get(&number)?;
        objects.resolve(id, *slot)
    }
}

impl fmt::Debug for ObjectNumbers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.by_id.fmt(f)
    }
}

impl Serialize for ObjectNumbers {
    fn serialize<S>(&self, serializer: S) -> result::Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        self.0.by_id.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ObjectNumbers {
    fn deserialize<D>(deserializer: D) -> result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let by_id = BTreeMap::<Arc<str>, u64>::deserialize(deserializer)?;
        let mut by_number = BTreeMap::new();
        for (id, &number) in &by_id {
            by_number
                .entry(number)
                .or_insert_with(|| (Arc::clone(id), None));
        }
        Ok(Self(Arc::new(NumberIndex {
            by_id,
            by_number,
            numbered_slots: 0,
        })))
    }
}

#[derive(Clone, Debug)]
pub(super) enum ObjectIdentities {
    Numbered(ObjectNumbers),
    // Standalone providers use the lexical object order at the time of the query.
    Ordered(Arc<ObjectOrder>),
}

impl ObjectIdentities {
    fn key(&self, number: ObjectId) -> Option<(&Arc<str>, Option<ObjectSlot>)> {
        match self {
            Self::Numbered(numbers) => numbers
                .0
                .by_number
                .get(&number.0)
                .map(|(id, slot)| (id, *slot)),
            Self::Ordered(order) => order.key(number.0).map(|key| (&key.id, Some(key.slot))),
        }
    }

    pub(super) fn get(&self, number: ObjectId) -> Option<&str> {
        self.key(number).map(|(id, _)| id.as_ref())
    }

    pub(super) fn number(&self, id: &str) -> Option<ObjectId> {
        match self {
            Self::Numbered(numbers) => numbers.get(id).copied().map(ObjectId),
            Self::Ordered(order) => order.number(id),
        }
    }

    pub(super) fn object<'game>(
        &self,
        objects: &'game ObjectTable,
        number: ObjectId,
    ) -> Option<&'game Object> {
        let (id, slot) = self.key(number)?;
        objects.resolve(id, slot)
    }
}

#[cfg(test)]
mod tests;
