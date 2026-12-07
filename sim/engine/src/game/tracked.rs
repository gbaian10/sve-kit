//! Authoritative fields whose mutable borrows retire the derived facts computed from them.

use core::fmt;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicU64, Ordering};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Names one unchanged content of a tracked field. Every number is issued once per process, so
/// equal versions mean equal content even across clones, rollbacks and replaced fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Version(u64);

const UNNAMED: u64 = 0;

fn issue() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Shared reads leave the version alone; any mutable borrow renames the content lazily.
pub(super) struct Tracked<T> {
    value: T,
    version: AtomicU64,
}

impl<T> Tracked<T> {
    pub(super) const fn new(value: T) -> Self {
        Self {
            value,
            version: AtomicU64::new(UNNAMED),
        }
    }

    pub(super) fn into_inner(self) -> T {
        self.value
    }

    /// The current content's name, issued on the first read after a write.
    pub(super) fn version(&self) -> Version {
        let current = self.version.load(Ordering::Relaxed);
        if current != UNNAMED {
            return Version(current);
        }
        let issued = issue();
        self.version.store(issued, Ordering::Relaxed);
        Version(issued)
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

impl<T> Deref for Tracked<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T> DerefMut for Tracked<T> {
    fn deref_mut(&mut self) -> &mut T {
        *self.version.get_mut() = UNNAMED;
        &mut self.value
    }
}

impl<T: Clone> Clone for Tracked<T> {
    fn clone(&self) -> Self {
        // Equal content keeps its name, so a fork can reuse facts proven before it diverged.
        Self {
            value: self.value.clone(),
            version: AtomicU64::new(self.version.load(Ordering::Relaxed)),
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

impl<T: Serialize> Serialize for Tracked<T> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        self.value.serialize(serializer)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Tracked<T> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        T::deserialize(deserializer).map(Self::new)
    }
}
