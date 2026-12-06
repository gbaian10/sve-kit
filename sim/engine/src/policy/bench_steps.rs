//! Record or time the very branches that the policy advances during public benchmarks.

use super::{Choice, Speculation};
use crate::game::player::SubmissionKind;
use core::cell::RefCell;

type Result = Option<SubmissionKind>;
type Advance<'operation> = dyn FnMut(&mut Speculation) -> Result + 'operation;
type Observe = dyn FnMut(&mut Speculation, &Choice, &mut Advance<'_>) -> Result;

std::thread_local! {
    static OBSERVER: RefCell<Option<Box<Observe>>> = const { RefCell::new(None) };
}

struct Reset;

impl Drop for Reset {
    fn drop(&mut self) {
        OBSERVER.with_borrow_mut(|observer| *observer = None);
    }
}

/// Observe native advances on this thread for the duration of `run`. The observer must
/// call the supplied advance once on the original branch and return its result.
///
/// # Panics
/// Panics if an observer is already installed on this thread.
pub fn observe<T, F>(observer: Box<Observe>, run: F) -> T
where
    F: FnOnce() -> T,
{
    OBSERVER.with_borrow_mut(|slot| {
        assert!(slot.is_none(), "nested benchmark edge observer");
        *slot = Some(observer);
    });
    let reset = Reset;
    let output = run();
    drop(reset);
    output
}

pub(super) fn intercept<F>(
    branch: &mut Speculation,
    choice: &Choice,
    mut advance: F,
) -> Option<Result>
where
    F: FnMut(&mut Speculation) -> Result,
{
    OBSERVER.with_borrow_mut(|slot| {
        slot.as_mut()
            .map(|observer| observer(branch, choice, &mut advance))
    })
}
