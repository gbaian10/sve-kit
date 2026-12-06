//! Physical slots and the two IR numbering scopes over them.

use super::{Object, Result, invalid};
#[cfg(feature = "bench-probes")]
use crate::bench_probes::wrote_slot;
use crate::ir::ObjectId;
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
#[cfg(feature = "bench-probes")]
use core::ptr::from_ref;
use core::{fmt, result};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug)]
struct Slot(usize);

#[derive(Clone, Debug)]
struct ObjectKey {
    id: Arc<str>,
    slot: Slot,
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
    slots: Vec<(Arc<str>, Object)>,
    order: Arc<ObjectOrder>,
    slots_by_id: Arc<HashMap<Arc<str>, Slot>>,
}

impl ObjectTable {
    pub(super) fn insert(&mut self, object: Object) -> bool {
        self.insert_key(object.id.clone(), object)
    }

    fn insert_key(&mut self, id: String, object: Object) -> bool {
        let Err(index) = self.order.search(&id) else {
            return false;
        };
        let id: Arc<str> = Arc::from(id);
        let slot = Slot(self.slots.len());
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
        self.slots.push((id, object));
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

    fn slot(&self, id: &str) -> Option<Slot> {
        self.slots_by_id.get(id).copied()
    }

    pub(super) fn contains_key(&self, id: &str) -> bool {
        self.slot(id).is_some()
    }

    pub(super) fn get(&self, id: &str) -> Option<&Object> {
        self.slots.get(self.slot(id)?.0).map(|(_, object)| object)
    }

    pub(super) fn get_mut(&mut self, id: &str) -> Option<&mut Object> {
        let slot = self.slot(id)?;
        #[cfg(feature = "bench-probes")]
        let table = from_ref(&*self).addr();
        self.slots.get_mut(slot.0).map(|(_, object)| {
            #[cfg(feature = "bench-probes")]
            wrote_slot(table, slot.0);
            object
        })
    }

    fn resolve(&self, id: &Arc<str>, slot: Option<Slot>) -> Option<&Object> {
        // Older scopes can outlive rollback, and restored saves can lay out the same IDs differently.
        slot.and_then(|slot| self.slots.get(slot.0))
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

    pub(super) fn iter(&self) -> impl Iterator<Item = (&str, &Object)> {
        self.order.keys.iter().filter_map(|key| {
            let (id, object) = self.slots.get(key.slot.0)?;
            Some((id.as_ref(), object))
        })
    }

    pub(super) fn for_each_mut(&mut self, mut visit: impl FnMut(&mut Object)) {
        #[cfg(feature = "bench-probes")]
        let table = from_ref(&*self).addr();
        for key in &self.order.keys {
            if let Some((_, object)) = self.slots.get_mut(key.slot.0) {
                #[cfg(feature = "bench-probes")]
                wrote_slot(table, key.slot.0);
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
    by_number: BTreeMap<u64, (Arc<str>, Option<Slot>)>,
    numbered_slots: usize,
}

#[derive(Clone, Default)]
pub(super) struct ObjectNumbers(Arc<NumberIndex>);

impl ObjectNumbers {
    pub(super) fn assign(&mut self, objects: &ObjectTable, next: &mut u64) -> Result<()> {
        if self.0.by_id.len() != self.0.by_number.len()
            || self
                .0
                .by_number
                .last_key_value()
                .is_some_and(|(&number, _)| number >= *next)
        {
            return Err(invalid("typed object identity was reused"));
        }
        if self.0.numbered_slots == objects.slots.len() {
            return Ok(());
        }
        let index = Arc::make_mut(&mut self.0);
        let mut pending = objects
            .slots
            .iter()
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
                .insert(number, (Arc::clone(id), Some(Slot(slot))));
        }
        *next = end;
        index.numbered_slots = objects.slots.len();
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
    fn key(&self, number: ObjectId) -> Option<(&Arc<str>, Option<Slot>)> {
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
