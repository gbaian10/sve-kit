//! The memoised derived facts of each object, for the content they were found in.

use super::admission::PlannedAbility;
use super::card::printed::PrintedPlan;
use super::grant::{EffectiveAbility, GrantOrigin};
use crate::Result;
use crate::game::memo::{Content, NumberingVersion, Shared};
use crate::game::object_table::ObjectSlot;
use crate::ir::GrantedAbility;
use alloc::collections::BTreeSet;
use alloc::sync::Arc;
use alloc::vec::Vec;
#[cfg(debug_assertions)]
use core::any::type_name;
use core::cell::{Cell, RefCell};

pub(in crate::game::internal) type StaticGrants = Result<Shared<(GrantedAbility, GrantOrigin)>>;

/// One object's facts, all found in `content`.
pub(in crate::game) struct Facts {
    content: Content,
    // Set once a fact here read an `Unfactored` field: the entry then holds in this numbering only.
    numbering: Option<NumberingVersion>,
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
            numbering: None,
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

    fn holds_in(&self, content: &Content) -> bool {
        self.content.same_inputs(content)
            && self
                .numbering
                .is_none_or(|numbering| numbering == content.numbering)
    }
}

// Objects past this slot are recomputed on each query, so one huge table cannot grow the thread.
const MAX_CACHED_SLOTS: usize = 1024;

std::thread_local! {
    // Indexed by slot: equal content holds the same object in each slot. An entry is reset when
    // its slot is queried in another content.
    static OBJECTS: RefCell<Vec<Option<Facts>>> = const { RefCell::new(Vec::new()) };
}

std::thread_local! {
    // Facts being derived on this thread, and whether the innermost one read an `Unfactored` field.
    static DERIVING: Cell<u32> = const { Cell::new(0) };
    static READ_NUMBERING: Cell<bool> = const { Cell::new(false) };
}

#[cfg(debug_assertions)]
std::thread_local! {
    static RECOMPUTING: Cell<bool> = const { Cell::new(false) };
}

/// Called on every read of an `Unfactored` field: the fact being derived depends on it.
pub(in crate::game) fn note_numbering_read() {
    if DERIVING.get() != 0 {
        READ_NUMBERING.set(true);
    }
}

/// One derivation; on exit the enclosing derivation inherits its reads.
struct Deriving {
    outer: bool,
}

impl Deriving {
    fn enter() -> Self {
        DERIVING.set(DERIVING.get().saturating_add(1));
        Self {
            outer: READ_NUMBERING.replace(false),
        }
    }
}

impl Drop for Deriving {
    fn drop(&mut self) {
        DERIVING.set(DERIVING.get().saturating_sub(1));
        READ_NUMBERING.set(READ_NUMBERING.get() || self.outer);
    }
}

fn derive<V>(compute: impl FnOnce() -> V) -> (V, bool) {
    let deriving = Deriving::enter();
    let value = compute();
    let read = READ_NUMBERING.get();
    drop(deriving);
    (value, read)
}

// Release the borrow before computing so one fact can query another.
pub(in crate::game) fn memoized<V>(
    content: Content,
    object: ObjectSlot,
    field: fn(&mut Facts) -> &mut Option<V>,
    compute: impl FnOnce() -> V,
) -> V
where
    V: Clone + PartialEq,
{
    #[cfg(debug_assertions)]
    if RECOMPUTING.get() {
        return derive(compute).0;
    }
    let index = object.index();
    let known = OBJECTS.with_borrow_mut(|objects| {
        let facts = objects
            .get_mut(index)?
            .as_mut()
            .filter(|facts| facts.holds_in(&content))?;
        Some((field(facts).clone()?, facts.numbering.is_some()))
    });
    if let Some((value, bound)) = known {
        if bound {
            note_numbering_read();
        }
        #[cfg(debug_assertions)]
        check(object, &value, bound, compute);
        return value;
    }
    let (value, read) = derive(compute);
    if index < MAX_CACHED_SLOTS {
        OBJECTS.with_borrow_mut(|objects| {
            if objects.len() <= index {
                objects.resize_with(index.saturating_add(1), || None);
            }
            if let Some(entry) = objects.get_mut(index) {
                if entry.as_ref().is_none_or(|facts| !facts.holds_in(&content)) {
                    *entry = Some(Facts::new(content));
                }
                if let Some(facts) = entry {
                    if read {
                        facts.numbering = Some(content.numbering);
                    }
                    *field(facts) = Some(value.clone());
                }
            }
        });
    }
    value
}

// A mismatch points to a change to the fact's inputs that bypassed `Tracked`'s `DerefMut`.
#[cfg(debug_assertions)]
fn check<V>(object: ObjectSlot, cached: &V, bound: bool, compute: impl FnOnce() -> V)
where
    V: PartialEq,
{
    struct RestoreMemoization<'flag>(&'flag Cell<bool>);

    impl Drop for RestoreMemoization<'_> {
        fn drop(&mut self) {
            self.0.set(false);
        }
    }

    let (fresh, read) = RECOMPUTING.with(|flag| {
        flag.set(true);
        let _restore = RestoreMemoization(flag);
        derive(compute)
    });
    assert!(
        bound || !read,
        "derived fact {} of {object:?} read a numbering field without being bound to it",
        type_name::<V>()
    );
    assert!(
        fresh == *cached,
        "stale derived fact {} of {object:?}: its inputs changed without a new version",
        type_name::<V>()
    );
}

#[cfg(test)]
mod tests {
    use super::{Facts, memoized};
    use crate::Result;
    use crate::catalog::Catalog;
    use crate::game::Game;
    use crate::ir::history_turn::HistoryPlan;
    use crate::ir::{ExecutionId, HistoryCount, Nat, PlayerId};
    use alloc::collections::BTreeSet;
    use alloc::sync::Arc;
    use core::cell::Cell;
    use core::panic::AssertUnwindSafe;
    use serde_json::{Value, json};
    use std::panic::{catch_unwind, resume_unwind};

    fn game() -> Game {
        let snapshot = json!({
            "number": "unit",
            "faces": [
                {"name":"Unit","card_class":"ニュートラル","card_type":"フォロワー","cost":"1","power":"1","hp":"1","traits":[],"text":null,"sections":[]},
                {"name":"Amulet","card_class":"ニュートラル","card_type":"アミュレット","cost":"1","power":"-","hp":"-","traits":[],"text":null,"sections":[]}
            ]
        })
        .to_string();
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
            "players":{"P1":{"zones":{"field":[{"id":"source","card":"unit"},{"id":"other","card":"unit"}]}}}
        });
        Game::new(catalog, &position, &Value::Null, &Value::Null, "memo-check").unwrap()
    }

    #[test]
    #[cfg_attr(
        not(debug_assertions),
        ignore = "the check runs only with debug assertions"
    )]
    #[should_panic(expected = "stale derived fact")]
    fn detects_stale_facts_after_recomputation_unwinds() {
        let game = game();
        let (content, source) = (game.content(), game.locate("source").unwrap());
        let kind = Cell::new(Some("フォロワー"));
        let read = || {
            memoized(
                content,
                source,
                |facts| &mut facts.object_type,
                || {
                    kind.get()
                        .map_or_else(|| resume_unwind(Box::new(())), |kind| Ok(Some(kind)))
                },
            )
        };
        assert_eq!(read(), Ok(Some("フォロワー")));
        kind.set(None);
        drop(catch_unwind(AssertUnwindSafe(&read)).unwrap_err());
        // Simulate bypassing Tracked's version update.
        kind.set(Some("アミュレット"));
        drop(read());
    }

    fn epoch_parity(game: &Game) -> Result<Option<&'static str>> {
        memoized(
            game.content(),
            game.locate("source")?,
            |facts| &mut facts.object_type,
            || {
                Ok(Some(if game.state.ir_epoch.value().is_multiple_of(2) {
                    "even"
                } else {
                    "odd"
                }))
            },
        )
    }

    fn held<V>(game: &Game, object: &str, field: fn(&mut Facts) -> &mut Option<V>) -> bool {
        let (content, index) = (game.content(), game.locate(object).unwrap().index());
        super::OBJECTS.with_borrow_mut(|objects| {
            objects
                .get_mut(index)
                .and_then(Option::as_mut)
                .filter(|facts| facts.holds_in(&content))
                .is_some_and(|facts| field(facts).is_some())
        })
    }

    fn take_numbers(game: &mut Game) {
        game.take_ir_epoch("epoch").unwrap();
        game.set_play_clock(7);
        *game.card_runtime.next_instance_mut() = 9;
        Arc::make_mut(game.card_runtime.instances_mut()).clear();
    }

    #[test]
    fn numbering_keeps_facts_that_never_read_it() {
        let mut game = game();
        assert_eq!(game.object_type("source"), Ok("フォロワー"));
        take_numbers(&mut game);
        assert!(held(&game, "source", |facts| &mut facts.object_type));
        let checkpoint = game.clone();
        game.object_mut("source")
            .unwrap()
            .state
            .set_face(1)
            .unwrap();
        assert!(!held(&game, "source", |facts| &mut facts.object_type));
        assert_eq!(game.object_type("source"), Ok("アミュレット"));
        let published = game.published_knowledge();
        game.restore_play_origin(checkpoint, published, None)
            .unwrap();
        assert_eq!(game.object_type("source"), Ok("フォロワー"));
    }

    #[test]
    fn facts_that_read_numbering_hold_only_while_it_holds() {
        let mut game = game();
        let first = epoch_parity(&game).unwrap();
        // Another object's fact that reads the bound one is bound through it.
        let read = |current: &Game| {
            memoized(
                current.content(),
                current.locate("other").unwrap(),
                |facts| &mut facts.keywords,
                || {
                    epoch_parity(current)
                        .map(|parity| Arc::new(parity.into_iter().map(str::to_owned).collect()))
                },
            )
        };
        let initial = read(&game).unwrap();
        assert!(held(&game, "source", |facts| &mut facts.object_type));
        assert!(held(&game, "other", |facts| &mut facts.keywords));
        game.take_ir_epoch("epoch").unwrap();
        assert!(!held(&game, "source", |facts| &mut facts.object_type));
        assert!(!held(&game, "other", |facts| &mut facts.keywords));
        assert_ne!(read(&game), Ok(initial));
        assert_ne!(epoch_parity(&game), Ok(first));
    }

    #[test]
    fn a_caught_nested_panic_preserves_the_outer_dependency() {
        let mut game = game();
        let read = |current: &Game| {
            memoized(
                current.content(),
                current.locate("source").unwrap(),
                |facts| &mut facts.object_type,
                || {
                    catch_unwind(AssertUnwindSafe(|| {
                        memoized(
                            current.content(),
                            current.locate("other").unwrap(),
                            |facts| &mut facts.object_type,
                            || {
                                if current.state.ir_epoch.value() == 0 {
                                    resume_unwind(Box::new(()));
                                }
                                Ok(Some("ready"))
                            },
                        )
                    }))
                    .unwrap_or(Ok(Some("fallback")))
                },
            )
        };

        assert_eq!(read(&game), Ok(Some("fallback")));
        game.take_ir_epoch("epoch").unwrap();
        assert_eq!(read(&game), Ok(Some("ready")));
    }

    #[test]
    fn reads_through_comparison_formatting_or_saving_bind_the_fact() {
        let readers: [fn(&Game) -> bool; 3] = [
            |game| format!("{:?}", game.state.ir_epoch).len().is_multiple_of(2),
            |game| game.state.ir_epoch == game.state.ir_epoch,
            |game| serde_json::to_value(&game.state.ir_epoch).is_ok(),
        ];
        for reader in readers {
            let mut game = game();
            drop(memoized(
                game.content(),
                game.locate("source").unwrap(),
                |facts| &mut facts.object_type,
                || Ok(reader(&game).then_some("read")),
            ));
            assert!(held(&game, "source", |facts| &mut facts.object_type));
            game.take_ir_epoch("epoch").unwrap();
            assert!(!held(&game, "source", |facts| &mut facts.object_type));
        }
    }

    #[test]
    fn an_ordinary_write_retires_facts_bound_to_numbering() {
        let mut game = game();
        let read = |current: &Game| {
            memoized(
                current.content(),
                current.locate("source").unwrap(),
                |facts| &mut facts.keywords,
                || {
                    let epoch = current.state.ir_epoch.value();
                    let kind = current.object_type("source")?;
                    Ok(Arc::new(BTreeSet::from([format!("{kind}@{epoch}")])))
                },
            )
        };
        let before = read(&game).unwrap();
        game.object_mut("source")
            .unwrap()
            .state
            .set_face(1)
            .unwrap();
        assert_ne!(read(&game), Ok(before));
    }

    #[test]
    fn borrowing_a_forks_number_for_writing_also_allows_a_read() {
        let mut game = game();
        let read = |current: &Game| {
            memoized(
                current.content(),
                current.locate("source").unwrap(),
                |facts| &mut facts.object_type,
                || {
                    let mut fork = current.clone();
                    Ok(Some(if *fork.state.ir_epoch_mut() == 0 {
                        "zero"
                    } else {
                        "later"
                    }))
                },
            )
        };
        assert_eq!(read(&game), Ok(Some("zero")));
        game.take_ir_epoch("epoch").unwrap();
        assert_eq!(read(&game), Ok(Some("later")));
    }

    #[test]
    fn provider_history_excludes_only_the_execution_matching_the_epoch() {
        let mut game = game();
        let epoch = ExecutionId(game.take_ir_epoch("epoch").unwrap());
        let controller = PlayerId { seat: 1 };
        game.internal_record_quick_activation(epoch, controller);
        game.internal_commit_union_burst(epoch, controller).unwrap();
        drop(memoized(
            game.content(),
            game.locate("source").unwrap(),
            |facts| &mut facts.object_type,
            || {
                game.provider_execution("source", None)
                    .map(|_| Some("built"))
            },
        ));
        let read = |current: &Game| {
            memoized(
                current.content(),
                current.locate("other").unwrap(),
                |facts| &mut facts.object_type,
                || {
                    let provider = current.provider_execution("source", None)?;
                    let quick = super::super::history_turn::count(
                        &provider,
                        current,
                        &HistoryPlan::QuickActivation {
                            exclude_current: true,
                        },
                        HistoryCount::Facts,
                    )?;
                    let ub = super::super::history_turn::count(
                        &provider,
                        current,
                        &HistoryPlan::Ub {
                            player: None,
                            exclude_current: true,
                        },
                        HistoryCount::Facts,
                    )?;
                    Ok(match (quick, ub) {
                        (Nat(0), Nat(0)) => Some("excluded"),
                        (Nat(1), Nat(1)) => Some("included"),
                        _ => None,
                    })
                },
            )
        };
        assert_eq!(read(&game), Ok(Some("excluded")));
        game.take_ir_epoch("epoch").unwrap();
        assert!(held(&game, "source", |facts| &mut facts.object_type));
        assert!(!held(&game, "other", |facts| &mut facts.object_type));
        assert_eq!(read(&game), Ok(Some("included")));
    }
}
