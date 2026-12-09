//! Tracked content lets read-only forks and rollbacks reuse facts on the querying thread.

use super::Game;
use super::tracked::Version;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ops::Deref;
use core::slice;

/// The inputs of every memoised fact.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::game) struct Content {
    state: Version,
    runtime: Version,
    // A hypothetical deal does not validate erased objects.
    hypothetical: bool,
    /// Also names the `Unfactored` fields, for the facts that read them.
    pub(in crate::game) numbering: NumberingVersion,
}

/// The content together with its `Unfactored` fields.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::game) struct NumberingVersion {
    state: Version,
    runtime: Version,
}

impl Content {
    /// Whether facts that read no `Unfactored` field still hold in `other`.
    pub(in crate::game) fn same_inputs(&self, other: &Self) -> bool {
        self.state == other.state
            && self.runtime == other.runtime
            && self.hypothetical == other.hypothetical
    }
}

impl Game {
    pub(in crate::game) fn content(&self) -> Content {
        Content {
            state: self.state.version(),
            runtime: self.card_runtime.version(),
            hypothetical: self.replay.deal.is_some(),
            numbering: NumberingVersion {
                state: self.state.numbering(),
                runtime: self.card_runtime.numbering(),
            },
        }
    }
}

/// A memoised list, read in place. An empty list allocates nothing.
#[derive(Debug)]
#[expect(
    clippy::rc_buffer,
    reason = "A computed list is shared as built, without copying its items into a slice."
)]
pub(in crate::game) struct Shared<T>(Option<Arc<Vec<T>>>);

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T: PartialEq> PartialEq for Shared<T> {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl<T> Shared<T> {
    pub(in crate::game) fn new(items: Vec<T>) -> Self {
        Self((!items.is_empty()).then(|| Arc::new(items)))
    }

    pub(in crate::game) const fn empty() -> Self {
        Self(None)
    }

    /// Whether both are the same list, not merely equal ones.
    pub(in crate::game) fn ptr_eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(left), Some(right)) => Arc::ptr_eq(left, right),
            (None, None) => true,
            _ => false,
        }
    }
}

impl<T> Deref for Shared<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        self.0.as_deref().map_or(&[], Vec::as_slice)
    }
}

impl<'list, T> IntoIterator for &'list Shared<T> {
    type Item = &'list T;
    type IntoIter = slice::Iter<'list, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
