//! The memoised derived facts of each object, for the content they were found in.

use super::admission::PlannedAbility;
use super::card::printed::PrintedPlan;
use super::grant::{EffectiveAbility, GrantOrigin};
use crate::Result;
use crate::game::memo::{Content, Shared};
use crate::ir::GrantedAbility;
use alloc::boxed::Box;
use alloc::collections::BTreeSet;
use alloc::sync::Arc;
use core::cell::RefCell;
use std::collections::HashMap;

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

type Objects = HashMap<Box<str>, Facts>;

const MAX_CACHED_OBJECTS: usize = 1024;

std::thread_local! {
    // Keyed by object identifier; an entry is reset when its object is queried in another content.
    static OBJECTS: RefCell<Objects> = RefCell::new(Objects::default());
}

// Release the borrow before computing so one fact can query another.
pub(in crate::game) fn memoized<V>(
    content: Content,
    key: &str,
    slot: fn(&mut Facts) -> &mut Option<V>,
    compute: impl FnOnce() -> V,
) -> V
where
    V: Clone,
{
    let known = OBJECTS.with_borrow_mut(|objects| {
        let facts = objects
            .get_mut(key)
            .filter(|facts| facts.content == content)?;
        slot(facts).clone()
    });
    if let Some(value) = known {
        return value;
    }
    let value = compute();
    OBJECTS.with_borrow_mut(|objects| {
        if let Some(facts) = objects.get_mut(key) {
            if facts.content != content {
                *facts = Facts::new(content);
            }
            *slot(facts) = Some(value.clone());
            return;
        }
        // Setup IDs can differ across games, so a long-lived thread must evict old entries.
        if objects.len() >= MAX_CACHED_OBJECTS {
            objects.clear();
        }
        let mut facts = Facts::new(content);
        *slot(&mut facts) = Some(value.clone());
        objects.insert(key.into(), facts);
    });
    value
}
