//! Authoritative fields whose mutable borrows retire the derived facts computed from them.

use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicU64, Ordering};
use core::{convert::identity, fmt};
use serde::{Deserialize, Serialize};

/// Equal versions identify equal fact inputs across clones, rollbacks and replaced fields.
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

impl<T> Tracked<T> {
    /// Writes a field that no derived fact reads; the content keeps its version.
    pub(super) fn unfactored_mut<F>(
        &mut self,
        field: impl FnOnce(&mut T) -> &mut Unfactored<F>,
    ) -> &mut F {
        *self.numbering.get_mut() = UNNAMED;
        &mut field(&mut self.value).0
    }
}

/// A field that derived facts rarely read, so writing it through [`Tracked::unfactored_mut`] keeps
/// its owner's version. A fact that reads it is kept only while the owner's numbering holds.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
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

impl<T: fmt::Debug> fmt::Debug for Unfactored<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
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
