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
#[cfg(debug_assertions)]
use core::{any::type_name, cell::Cell};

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

#[cfg(debug_assertions)]
std::thread_local! {
    static RECOMPUTING: Cell<bool> = const { Cell::new(false) };
}

// Release the borrow before computing so one fact can query another.
pub(in crate::game) fn memoized<V>(
    content: Content,
    object: ObjectSlot,
    field: fn(&mut Facts) -> &mut Option<V>,
    compute: impl Fn() -> V,
) -> V
where
    V: Clone + PartialEq,
{
    #[cfg(debug_assertions)]
    if RECOMPUTING.get() {
        return compute();
    }
    let index = object.index();
    let known = OBJECTS.with_borrow_mut(|objects| {
        let facts = objects
            .get_mut(index)?
            .as_mut()
            .filter(|facts| facts.content == content)?;
        field(facts).clone()
    });
    if let Some(value) = known {
        #[cfg(debug_assertions)]
        check(object, &value, &compute);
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

// Debug builds and tests recompute every hit from scratch. A difference means a write changed the
// fact's inputs without retiring the version: only `DerefMut` on `Tracked` may change them.
#[cfg(debug_assertions)]
fn check<V>(object: ObjectSlot, cached: &V, compute: &impl Fn() -> V)
where
    V: PartialEq,
{
    RECOMPUTING.set(true);
    let fresh = compute();
    RECOMPUTING.set(false);
    assert!(
        fresh == *cached,
        "stale derived fact {} of {object:?}: its inputs changed without a new version",
        type_name::<V>()
    );
}

#[cfg(test)]
mod tests {
    use super::memoized;
    use crate::catalog::Catalog;
    use crate::game::Game;
    use alloc::sync::Arc;
    use core::cell::Cell;
    use serde_json::{Value, json};

    fn game() -> Game {
        let snapshot = json!({"number":"unit","faces":[{"name":"Unit","card_class":"ニュートラル","card_type":"フォロワー","cost":"1","power":"1","hp":"1","traits":[],"text":null,"sections":[]}]}).to_string();
        let registry = json!({"format":1_u8,"kind":"keyword_registry","rule_names":{}}).to_string();
        let document =
            json!({"format":1_u8,"kind":"fixture_cards","cards":{"unit":{"status":"complete"}}})
                .to_string();
        let catalog = Arc::new(
            Catalog::from_fixture_documents(
                &snapshot,
                &registry,
                &[("unit.yaml".into(), document)],
            )
            .unwrap(),
        );
        let position = json!({
            "history":"none",
            "turn":{"active":"P1","first_player":"P1","phase":"main"},
            "players":{"P1":{"zones":{"field":[{"id":"source","card":"unit"}]}}}
        });
        Game::new(catalog, &position, &Value::Null, &Value::Null, "memo-check").unwrap()
    }

    #[test]
    #[cfg_attr(
        not(debug_assertions),
        ignore = "the check runs only with debug assertions"
    )]
    #[should_panic(expected = "stale derived fact")]
    fn inputs_changed_without_a_new_version_fail_the_check() {
        let game = game();
        let (content, source) = (game.content(), game.locate("source").unwrap());
        let kind = Cell::new("フォロワー");
        let read = || {
            memoized(
                content,
                source,
                |facts| &mut facts.object_type,
                || Ok(Some(kind.get())),
            )
        };
        assert_eq!(read(), Ok(Some("フォロワー")));
        // As a write that skipped `DerefMut`: the input changes, the version stays.
        kind.set("アミュレット");
        drop(read());
    }
}
