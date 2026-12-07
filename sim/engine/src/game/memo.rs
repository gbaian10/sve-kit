//! Derived facts kept per tracked content on the querying thread.
//!
//! A fact is a pure function of the authoritative state, the installed card runtime, the shared
//! catalogue and whether the game is a hypothetical deal. Tracked fields name each content once,
//! so a fact found for one name holds for every game showing that name: a fork before it writes,
//! a rollback target, a restored copy. Any mutable borrow of those fields renames the content.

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
}

impl Game {
    pub(in crate::game) fn content(&self) -> Content {
        Content {
            state: self.state.version(),
            runtime: self.card_runtime.version(),
            hypothetical: self.replay.deal.is_some(),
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

impl<T> Shared<T> {
    pub(in crate::game) fn new(items: Vec<T>) -> Self {
        Self((!items.is_empty()).then(|| Arc::new(items)))
    }

    pub(in crate::game) const fn empty() -> Self {
        Self(None)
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
