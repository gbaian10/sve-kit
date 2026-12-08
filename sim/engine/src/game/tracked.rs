//! Authoritative fields whose mutable borrows retire the derived facts computed from them.

use crate::ir::AbilityInstanceId;
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicU64, Ordering};
use core::{convert::identity, fmt};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Versions let facts survive cloning and rollback until one of their inputs changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Version(u64);

const UNNAMED: u64 = 0;

fn issue() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

// Keep the first published name so a concurrent reader cannot retire valid facts.
fn named(slot: &AtomicU64) -> Version {
    let current = slot.load(Ordering::Relaxed);
    if current != UNNAMED {
        return Version(current);
    }
    let issued = issue();
    let version = slot
        .compare_exchange(UNNAMED, issued, Ordering::Relaxed, Ordering::Relaxed)
        .map_or_else(identity, |_| issued);
    Version(version)
}

/// Shared reads leave the version alone; any mutable borrow renames the content lazily.
#[derive(Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct Tracked<T> {
    value: T,
    #[serde(skip)]
    version: AtomicU64,
    // Renamed by every write, including those to `Unfactored` fields.
    #[serde(skip)]
    numbering: AtomicU64,
}

impl<T> Tracked<T> {
    pub(super) const fn new(value: T) -> Self {
        Self {
            value,
            version: AtomicU64::new(UNNAMED),
            numbering: AtomicU64::new(UNNAMED),
        }
    }

    pub(super) fn into_inner(self) -> T {
        self.value
    }

    /// Names the content every derived fact reads.
    pub(super) fn version(&self) -> Version {
        named(&self.version)
    }

    /// Names the content together with its `Unfactored` fields, for the facts that read them.
    pub(super) fn numbering(&self) -> Version {
        named(&self.numbering)
    }

    fn borrow_numbering_mut(&mut self) {
        // A derivation can clone its inputs and read the old value through a mutable borrow.
        super::internal::memo::note_numbering_read();
        *self.numbering.get_mut() = UNNAMED;
    }
}

/// Event, group and decision numbers name nodes and events; no derived fact reads them.
#[derive(Clone, Copy)]
pub(super) enum Numbering {
    Event,
    Group,
    Decision,
}

impl Tracked<super::State> {
    /// Takes the next number. The content keeps its version: these counters only name events
    /// and rule nodes.
    pub(super) const fn advance(&mut self, numbering: Numbering) -> u64 {
        let state = &mut self.value;
        let counter = match numbering {
            Numbering::Event => &mut state.next_event,
            Numbering::Group => &mut state.next_group,
            Numbering::Decision => &mut state.next_decision,
        };
        let number = *counter;
        *counter = number.saturating_add(1);
        number
    }
}

impl Tracked<super::internal::CardRuntime> {
    /// The execution's progress, which no derived fact reads; changing it keeps the version.
    pub(super) const fn control_mut(&mut self) -> &mut super::internal::ExecutionControl {
        &mut self.value.control
    }
}

impl Tracked<super::State> {
    pub(super) fn ir_epoch_mut(&mut self) -> &mut u64 {
        self.borrow_numbering_mut();
        &mut self.value.ir_epoch.0
    }

    pub(super) fn play_clock_mut(&mut self) -> &mut u64 {
        self.borrow_numbering_mut();
        &mut self.value.ir_play_clock.0
    }
}

impl Tracked<super::internal::CardRuntime> {
    pub(super) fn next_instance_mut(&mut self) -> &mut u64 {
        self.borrow_numbering_mut();
        &mut self.value.next_instance.0
    }

    pub(super) fn instances_mut(
        &mut self,
    ) -> &mut Arc<BTreeMap<super::internal::PrintedInstanceKey, AbilityInstanceId>> {
        self.borrow_numbering_mut();
        &mut self.value.instances.0
    }

    pub(super) fn keyword_instances_mut(
        &mut self,
    ) -> &mut Arc<BTreeMap<super::internal::GrantedInstanceKey, AbilityInstanceId>> {
        self.borrow_numbering_mut();
        &mut self.value.keyword_instances.0
    }
}

/// Numbering writes keep ordinary facts valid. Reads, including comparison, formatting and
/// serialization, bind the fact to the numbering version until it changes.
#[derive(Clone, Default)]
pub(super) struct Unfactored<T>(T);

impl<T> Unfactored<T> {
    pub(super) const fn new(value: T) -> Self {
        Self(value)
    }

    pub(super) fn get(&self) -> &T {
        super::internal::memo::note_numbering_read();
        &self.0
    }
}

impl<T: Copy> Unfactored<T> {
    pub(super) fn value(&self) -> T {
        *self.get()
    }
}

impl<T: PartialEq> PartialEq for Unfactored<T> {
    fn eq(&self, other: &Self) -> bool {
        self.get() == other.get()
    }
}

impl<T: Eq> Eq for Unfactored<T> {}

impl<T: fmt::Debug> fmt::Debug for Unfactored<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.get().fmt(f)
    }
}

impl<T: Serialize> Serialize for Unfactored<T> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        self.get().serialize(serializer)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Unfactored<T> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        T::deserialize(deserializer).map(Self)
    }
}

impl<T> Deref for Tracked<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T> DerefMut for Tracked<T> {
    fn deref_mut(&mut self) -> &mut T {
        *self.version.get_mut() = UNNAMED;
        *self.numbering.get_mut() = UNNAMED;
        &mut self.value
    }
}

impl<T: Clone> Clone for Tracked<T> {
    fn clone(&self) -> Self {
        // Equal content keeps its name, so a fork can reuse facts proven before it diverged.
        Self {
            value: self.value.clone(),
            version: AtomicU64::new(self.version.load(Ordering::Relaxed)),
            numbering: AtomicU64::new(self.numbering.load(Ordering::Relaxed)),
        }
    }
}

impl<T: fmt::Debug> fmt::Debug for Tracked<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.value.fmt(f)
    }
}

impl<T: Default> Default for Tracked<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}
