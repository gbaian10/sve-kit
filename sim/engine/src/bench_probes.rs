//! Optional work counters for native engine benchmarks.

use alloc::collections::BTreeSet;
use core::cell::RefCell;

const SLOTS_PER_PAGE: usize = 16;

std::thread_local! {
    static ACTIVE: RefCell<Option<Work>> = const { RefCell::new(None) };
}

/// Object storage touched (including throwaway probes), and whole-game clones.
#[derive(Debug, Default)]
pub struct Work {
    /// Every mutable slot access or insertion, including repeat accesses.
    pub writes: usize,
    /// Distinct slot indices across the live game and its temporary copies.
    pub slots: BTreeSet<usize>,
    /// Times the derived game clone created a fresh input cache.
    pub clones: usize,
}

impl Work {
    /// Distinct logical 16-slot pages containing a touched slot.
    #[must_use]
    pub fn pages(&self) -> usize {
        self.slots
            .iter()
            .map(|slot| slot / SLOTS_PER_PAGE)
            .collect::<BTreeSet<_>>()
            .len()
    }
}

struct Reset;

impl Drop for Reset {
    fn drop(&mut self) {
        ACTIVE.with_borrow_mut(|active| *active = None);
    }
}

/// Collect work on this thread while running one benchmark operation.
///
/// # Panics
/// Panics if called from within another measurement.
pub fn measure<T, F>(run: F) -> (T, Work)
where
    F: FnOnce() -> T,
{
    ACTIVE.with_borrow_mut(|active| {
        assert!(active.is_none(), "nested benchmark probe");
        *active = Some(Work::default());
    });
    let reset = Reset;
    let output = run();
    let work = ACTIVE.with_borrow_mut(Option::take).unwrap_or_default();
    drop(reset);
    (output, work)
}

pub(crate) fn copied_game() {
    ACTIVE.with_borrow_mut(|active| {
        if let Some(work) = active {
            work.clones = work.clones.saturating_add(1);
        }
    });
}

pub(crate) fn wrote_slot(slot: usize) {
    ACTIVE.with_borrow_mut(|active| {
        if let Some(work) = active {
            work.writes = work.writes.saturating_add(1);
            work.slots.insert(slot);
        }
    });
}
