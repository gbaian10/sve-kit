//! The memoised derived facts of each object, for the content they were found in.

use super::admission::PlannedAbility;
use super::card::printed::PrintedPlan;
use super::grant::{EffectiveAbility, GrantOrigin};
use crate::Result;
use crate::game::memo::{Content, Shared};
use crate::game::object_table::ObjectSlot;
use crate::ir::GrantedAbility;
use alloc::collections::BTreeSet;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::cell::RefCell;

pub(in crate::game::internal) type StaticGrants = Result<Shared<(GrantedAbility, GrantOrigin)>>;

/// One object's facts, all found in `content`.
pub(in crate::game) struct Facts {
    content: Content,
    pub(in crate::game::internal) printed_plans: Option<Result<Shared<PrintedPlan>>>,
    pub(in crate::game::internal) printed: Option<Result<Shared<PlannedAbility>>>,
    pub(in crate::game::internal) local: Option<Result<Shared<EffectiveAbility>>>,
    pub(in crate::game::internal) effective: Option<Result<Shared<EffectiveAbility>>>,
    pub(in crate::game::internal) unfiltered_grants: Option<StaticGrants>,
    pub(in crate::game::internal) grants: Option<StaticGrants>,
    pub(in crate::game) keywords: Option<Result<Arc<BTreeSet<String>>>>,
    pub(in crate::game) object_type: Option<Result<Option<&'static str>>>,
}

impl Facts {
    const fn new(content: Content) -> Self {
        Self {
            content,
            printed_plans: None,
            printed: None,
            local: None,
            effective: None,
            unfiltered_grants: None,
            grants: None,
            keywords: None,
            object_type: None,
        }
    }
}

// Objects past this slot are recomputed on each query, so one huge table cannot grow the thread.
const MAX_CACHED_SLOTS: usize = 1024;

std::thread_local! {
    // Indexed by slot: equal content holds the same object in each slot. An entry is reset when
    // its slot is queried in another content.
    static OBJECTS: RefCell<Vec<Option<Facts>>> = const { RefCell::new(Vec::new()) };
}

// Release the borrow before computing so one fact can query another.
pub(in crate::game) fn memoized<V>(
    content: Content,
    object: ObjectSlot,
    field: fn(&mut Facts) -> &mut Option<V>,
    compute: impl FnOnce() -> V,
) -> V
where
    V: Clone,
{
    let index = object.index();
    let known = OBJECTS.with_borrow_mut(|objects| {
        let facts = objects
            .get_mut(index)?
            .as_mut()
            .filter(|facts| facts.content == content)?;
        field(facts).clone()
    });
    if let Some(value) = known {
        return value;
    }
    let value = compute();
    if index < MAX_CACHED_SLOTS {
        OBJECTS.with_borrow_mut(|objects| {
            if objects.len() <= index {
                objects.resize_with(index.saturating_add(1), || None);
            }
            if let Some(entry) = objects.get_mut(index) {
                if entry.as_ref().is_none_or(|facts| facts.content != content) {
                    *entry = Some(Facts::new(content));
                }
                if let Some(facts) = entry {
                    *field(facts) = Some(value.clone());
                }
            }
        });
    }
    value
}
