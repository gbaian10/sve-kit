//! Optional work counters for native engine benchmarks.

use alloc::collections::BTreeSet;
use core::cell::{Cell, RefCell};

const SLOTS_PER_PAGE: usize = 16;

std::thread_local! {
    static ACTIVE: RefCell<Option<Work>> = const { RefCell::new(None) };
    static LIVE: Cell<Option<usize>> = const { Cell::new(None) };
}

/// Mutable object accesses and insertions over some set of object tables.
#[derive(Debug, Default)]
pub struct Touched {
    /// Every mutable slot access or insertion, including repeat accesses.
    pub writes: usize,
    /// Distinct slot indices, deduplicated by number across the counted tables.
    pub slots: BTreeSet<usize>,
}

impl Touched {
    /// Distinct logical 16-slot pages containing a touched slot.
    #[must_use]
    pub fn pages(&self) -> usize {
        self.slots
            .iter()
            .map(|slot| slot / SLOTS_PER_PAGE)
            .collect::<BTreeSet<_>>()
            .len()
    }

    fn record(&mut self, slot: usize) {
        self.writes = self.writes.saturating_add(1);
        self.slots.insert(slot);
    }
}

/// Object storage touched, and whole-game clones.
#[derive(Debug, Default)]
pub struct Work {
    /// Every table, including throwaway probes, rollback targets and hypothetical deals.
    pub all: Touched,
    /// Only the table of the game a hosted submission is applied to, while it is applied.
    pub live: Touched,
    /// Times the derived game clone created a fresh input cache.
    pub clones: usize,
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

/// Marks one table as the submitted game's own until dropped.
pub(crate) struct Live(Option<usize>);

impl Drop for Live {
    fn drop(&mut self) {
        LIVE.set(self.0);
    }
}

/// The table at `table` receives a hosted submission until the guard drops. The game stays in
/// place for the whole submission, rollback included, so its table keeps this address.
pub(crate) fn live_table(table: usize) -> Live {
    Live(LIVE.replace(Some(table)))
}

pub(crate) fn copied_game() {
    ACTIVE.with_borrow_mut(|active| {
        if let Some(work) = active {
            work.clones = work.clones.saturating_add(1);
        }
    });
}

pub(crate) fn wrote_slot(table: usize, slot: usize) {
    ACTIVE.with_borrow_mut(|active| {
        if let Some(work) = active {
            work.all.record(slot);
            if LIVE.get() == Some(table) {
                work.live.record(slot);
            }
        }
    });
}
