//! The memoised derived facts of each object, for the content they were found in.

use super::admission::PlannedAbility;
use super::card::printed::PrintedSet;
use super::card::static_keywords::ProviderGrants;
use super::grant::{EffectiveAbility, GrantOrigin};
use crate::Result;
use crate::game::Game;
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
    pub(in crate::game::internal) printed_set: Option<Result<Option<Arc<PrintedSet>>>>,
    pub(in crate::game::internal) printed: Option<Result<Shared<PlannedAbility>>>,
    pub(in crate::game::internal) local: Option<Result<Shared<EffectiveAbility>>>,
    pub(in crate::game::internal) effective: Option<Result<Shared<EffectiveAbility>>>,
    pub(in crate::game::internal) unfiltered_grants: Option<StaticGrants>,
    pub(in crate::game::internal) grants: Option<StaticGrants>,
    pub(in crate::game) keywords: Option<Result<Arc<BTreeSet<String>>>>,
    pub(in crate::game) object_type: Option<Result<Option<&'static str>>>,
    pub(in crate::game::internal) provider_grants: Option<Result<Option<Arc<ProviderGrants>>>>,
}

impl Facts {
    const fn new(content: Content) -> Self {
        Self {
            content,
            numbering: None,
            printed_set: None,
            printed: None,
            local: None,
            effective: None,
            unfiltered_grants: None,
            grants: None,
            keywords: None,
            object_type: None,
            provider_grants: None,
        }
    }

    fn holds_in(&self, content: Content, game: &Game) -> bool {
        self.content == content
            && self
                .numbering
                .is_none_or(|numbering| numbering == game.numbering_version())
    }
}

#[derive(Clone, Copy)]
struct SourceAvailability {
    content: Content,
    numbering: Option<NumberingVersion>,
}

// Objects past this slot are recomputed on each query, so one huge table cannot grow the thread.
const MAX_CACHED_SLOTS: usize = 1024;

std::thread_local! {
    // Indexed by slot: equal content holds the same object in each slot. An entry is reset when
    // its slot is queried in another content.
    static OBJECTS: RefCell<Vec<Option<Facts>>> = const { RefCell::new(Vec::new()) };
    // A success covers all query labels in this content, including those read by nested facts.
    static AVAILABLE_SOURCES: Cell<Option<SourceAvailability>> = const { Cell::new(None) };
}

std::thread_local! {
    // The innermost derivation's numbering dependency, or `None` outside derivation.
    static READ_NUMBERING: Cell<Option<bool>> = const { Cell::new(None) };
}

#[cfg(debug_assertions)]
std::thread_local! {
    static RECOMPUTING: Cell<bool> = const { Cell::new(false) };
}

/// Called on every read of an `Unfactored` field: the fact being derived depends on it.
pub(in crate::game) fn note_numbering_read() {
    if READ_NUMBERING.get() == Some(false) {
        READ_NUMBERING.set(Some(true));
    }
}

/// One derivation; on exit the enclosing derivation inherits its reads.
struct Deriving(Option<bool>);

impl Deriving {
    fn enter() -> Self {
        Self(READ_NUMBERING.replace(Some(false)))
    }
}

impl Drop for Deriving {
    fn drop(&mut self) {
        READ_NUMBERING.set(
            self.0
                .map(|outer| outer || READ_NUMBERING.get() == Some(true)),
        );
    }
}

fn derive<V>(compute: impl FnOnce() -> V) -> (V, bool) {
    let deriving = Deriving::enter();
    let value = compute();
    let read = READ_NUMBERING.get() == Some(true);
    drop(deriving);
    (value, read)
}

/// Only a completed success is shared. Each failed query still reports its own diagnostic.
pub(in crate::game) fn memoized_source_availability(
    game: &Game,
    scan: impl FnOnce() -> bool,
) -> bool {
    #[cfg(debug_assertions)]
    if RECOMPUTING.get() {
        return derive(scan).0;
    }

    let content = game.content();
    if let Some(saved) = AVAILABLE_SOURCES.get().filter(|saved| {
        saved.content == content
            && saved
                .numbering
                .is_none_or(|numbering| numbering == game.numbering_version())
    }) {
        let read_numbering = saved.numbering.is_some();
        if read_numbering {
            note_numbering_read();
        }
        #[cfg(debug_assertions)]
        {
            let (available, read) = recompute(scan);
            assert!(available, "stale ability source validation");
            assert!(
                read_numbering || !read,
                "uncaptured numbering in ability source validation"
            );
        };
        return true;
    }

    let (available, read_numbering) = derive(scan);
    if available {
        AVAILABLE_SOURCES.set(Some(SourceAvailability {
            content,
            numbering: read_numbering.then(|| game.numbering_version()),
        }));
    }
    available
}

// Release the borrow before computing so one fact can query another.
pub(in crate::game) fn memoized<V>(
    game: &Game,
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
    let content = game.content();
    let index = object.index();
    let known = OBJECTS.with_borrow_mut(|objects| {
        let facts = objects
            .get_mut(index)?
            .as_mut()
            .filter(|facts| facts.holds_in(content, game))?;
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
                if entry
                    .as_ref()
                    .is_none_or(|facts| !facts.holds_in(content, game))
                {
                    *entry = Some(Facts::new(content));
                }
                if let Some(facts) = entry {
                    if read {
                        facts.numbering = Some(game.numbering_version());
                    }
                    *field(facts) = Some(value.clone());
                }
            }
        });
    }
    value
}

#[cfg(debug_assertions)]
fn recompute<V>(compute: impl FnOnce() -> V) -> (V, bool) {
    // The recomputation's reads stay out of the enclosing derivation: only the hit path's own
    // report may bind it, or a missing report would pass here and fail in release builds.
    struct RestoreMemoization<'flag> {
        recomputing: &'flag Cell<bool>,
        read: Option<bool>,
    }

    impl Drop for RestoreMemoization<'_> {
        fn drop(&mut self) {
            self.recomputing.set(false);
            READ_NUMBERING.set(self.read);
        }
    }

    RECOMPUTING.with(|flag| {
        flag.set(true);
        let _restore = RestoreMemoization {
            recomputing: flag,
            read: READ_NUMBERING.get(),
        };
        derive(compute)
    })
}

// A mismatch points to a change to the fact's inputs that bypassed `Tracked`'s `DerefMut`.
#[cfg(debug_assertions)]
fn check<V>(object: ObjectSlot, cached: &V, bound: bool, compute: impl FnOnce() -> V)
where
    V: PartialEq,
{
    let (fresh, read) = recompute(compute);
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
    use super::memoized;
    use crate::Result;
    use crate::catalog::Catalog;
    use crate::game::Game;
    use crate::game::tracked::Unfactored;
    use crate::ir::history_turn::HistoryPlan;
    use crate::ir::{ExecutionId, HistoryCount, Nat, PlayerId};
    use alloc::collections::BTreeSet;
    use alloc::sync::Arc;
    use core::cell::Cell;
    use core::panic::AssertUnwindSafe;
    use serde_json::{Value, json};
    use std::panic::{catch_unwind, resume_unwind};

    #[cfg(debug_assertions)]
    #[test]
    fn source_validation_hits_report_numbering_through_nested_facts() {
        use crate::game::knowledge::ViewerKnowledge;

        let mut game = game();
        game.state.knowledge = ViewerKnowledge::default();
        let original = game.content();
        let original_numbering = game.numbering_version();
        assert_eq!(epoch_parity(&game), Ok(Some("even")));
        let outer = |position: &Game| {
            memoized(
                position,
                position.locate("other")?,
                |facts| &mut facts.object_type,
                || {
                    Ok(super::memoized_source_availability(position, || {
                        epoch_parity(position) == Ok(Some("even"))
                    })
                    .then_some("available"))
                },
            )
        };

        // The outer fact must receive the dependency even when availability and parity are warm.
        assert!(super::memoized_source_availability(&game, || {
            epoch_parity(&game) == Ok(Some("even"))
        }));
        assert_eq!(outer(&game), Ok(Some("available")));
        assert_eq!(outer(&game), Ok(Some("available")));
        let origin = game.clone();
        *game.state.ir_epoch_mut() = 1;
        let published = game.published_knowledge();
        game.restore_play_origin(origin, published, None).unwrap();
        let changed = game.content();
        assert_eq!(original, changed);
        assert_ne!(original_numbering, game.numbering_version());
        assert_eq!(outer(&game), Ok(None));
    }

    #[cfg(all(debug_assertions, feature = "runner"))]
    fn play_fixture() -> Game {
        use crate::game::repository;

        let initial = json!({
            "history": "explicit",
            "turn": {"active":"P1","first_player":"P1","phase":"main","elapsed_turns":{"P1":7_u8,"P2":6_u8}},
            "players": {
                "P1": {"leader":{"class":"ニュートラル","life":20_u8},"pp":{"current":0_u8,"max":10_u8},
                    "zones":{"field":[{"id":"a-target","card":"BP17-022"},
                        {"id":"z-target","card":"BP17-035"}],
                        "hand":[{"id":"spell","card":"BP17-030"}]}},
                "P2": {"leader":{"class":"ニュートラル","life":20_u8},
                    "zones":{"hand":[{"id":"erased","card":"BP01-171"}]}}
            }
        });
        Game::from_selected_effects(
            repository::selection().clone(),
            &initial,
            &Value::Null,
            &Value::Null,
            "source-rollback",
        )
        .unwrap()
    }

    #[cfg(debug_assertions)]
    fn assert_sources_available(position: &Game) {
        position.require_ability_sources("test").unwrap();
        let (warm, read_when_warm) = super::derive(|| position.require_ability_sources("test"));
        let (cold, read_when_cold) = super::recompute(|| position.require_ability_sources("test"));
        assert_eq!(warm, cold);
        assert!(read_when_warm || !read_when_cold);
    }

    #[cfg(all(debug_assertions, feature = "runner"))]
    #[test]
    fn source_validation_follows_frozen_play_origins() {
        use crate::game::player::{
            Command, Input, MainActionAnswer, MainIntentKind, QuestionShape, SubmissionKind, Viewer,
        };

        let mut board = play_fixture();
        let Input::Question(root) = board.input(Viewer::P1) else {
            panic!("expected a main action");
        };
        let QuestionShape::ActionWindow(actions) = &root.shape else {
            panic!("expected main actions");
        };
        let intent = actions
            .intents
            .iter()
            .find(|intent| matches!(intent.kind, MainIntentKind::Play { .. }))
            .unwrap();
        let play = Command::MainAction {
            token: root.token,
            intent: intent.id.clone(),
            answer: MainActionAnswer::None,
        };
        assert_sources_available(&board);
        let origin = board.content();
        let origin_numbering = board.numbering_version();
        let declared = board.submit_player(Viewer::P1, play.clone());
        assert_eq!(declared.kind, SubmissionKind::Applied);
        let Input::Question(pending) = declared.input else {
            panic!("the play must ask for a target");
        };
        assert!(pending.withdrawable);
        assert_sources_available(&board);
        let reverted = board.submit_player(
            Viewer::P1,
            Command::Withdraw {
                token: pending.token,
            },
        );
        assert_eq!(reverted.kind, SubmissionKind::Reverted);
        let Input::Question(reopened) = reverted.input else {
            panic!("withdrawal must return to the main window");
        };
        let QuestionShape::ActionWindow(choices) = &reopened.shape else {
            panic!("expected main actions after withdrawal");
        };
        assert_ne!(root.token, reopened.token);
        assert!(choices.intents.iter().any(|option| {
            matches!(&option.kind, MainIntentKind::Play { card } if card.physical.card == "BP17-030")
        }));
        assert_sources_available(&board);
        let restored = board.content();
        // Returning a real play merges knowledge already disclosed to the two seats.
        assert_ne!(origin, restored);
        let restored_numbering = board.numbering_version();
        assert_ne!(origin_numbering, restored_numbering);
        let rejected = board.submit_player(Viewer::P1, play);
        assert_eq!(rejected.kind, SubmissionKind::Rejected);
        assert_eq!(rejected.input, Input::Question(reopened));
        assert_eq!(rejected.input, board.input(Viewer::P1));
        assert_eq!(board.content(), restored);
        assert_eq!(board.numbering_version(), restored_numbering);
    }

    #[cfg(debug_assertions)]
    #[test]
    fn source_validation_rechecks_admission_and_hypothetical_voids() {
        use crate::EngineFailure;
        use crate::game::replay::Coordinates;
        use crate::ir::{CardProgram, WellFormedCardProgram};

        let mut board = game();
        let no_abilities = WellFormedCardProgram::check(CardProgram {
            card_play_costs: vec![],
            abilities: vec![],
        })
        .unwrap();
        board.load_internal_card("sentinel", &no_abilities).unwrap();
        let sentinel_only = Arc::clone(&board.card_runtime.definitions);
        board.load_internal_card("unit", &no_abilities).unwrap();
        assert_sources_available(&board);
        let restored = board.content();
        let admitted = Arc::clone(&board.card_runtime.definitions);
        board.card_runtime.definitions = sentinel_only;
        assert_ne!(restored, board.content());
        for label in ["first source check", "second source check"] {
            let found = board.require_ability_sources(label).unwrap_err();
            let (cold, _) = super::recompute(|| board.require_ability_sources(label));
            assert_eq!(found, cold.unwrap_err());
            let EngineFailure::Unsupported(message) = found else {
                panic!("expected an unadmitted printing");
            };
            assert!(message.contains("holder other "));
            assert!(message.contains(&format!("query {label} active zones")));
        }
        board.card_runtime.definitions = admitted;
        assert_sources_available(&board);

        let erased = board.object_mut("source").unwrap();
        erased.zone = "void".into();
        erased.card = "unadmitted".into();
        erased.printing_slot = None;
        board.require_ability_sources("authority").unwrap_err();
        board.replay = Coordinates::for_deal(&board);
        assert_sources_available(&board);
        board.replay = Coordinates::default();
        board.require_ability_sources("authority").unwrap_err();
    }

    fn game() -> Game {
        let snapshot = ["unit", "sentinel"]
            .map(|number| {
                json!({
                    "number": number,
                    "faces": [
                        {"name":"Unit","card_class":"ニュートラル","card_type":"フォロワー","cost":"1","power":"1","hp":"1","traits":[],"text":null,"sections":[]},
                        {"name":"Amulet","card_class":"ニュートラル","card_type":"アミュレット","cost":"1","power":"-","hp":"-","traits":[],"text":null,"sections":[]}
                    ]
                })
                .to_string()
            })
            .join("\n");
        let registry = json!({"format":1_u8,"kind":"keyword_registry","rule_names":{}}).to_string();
        let document = json!({"format":1_u8,"kind":"fixture_cards","cards":{
            "unit":{"status":"complete"}, "sentinel":{"status":"complete"}
        }})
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
        let source = game.locate("source").unwrap();
        let kind = Cell::new(Some("フォロワー"));
        let read = || {
            memoized(
                &game,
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
            game,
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

    // A reused list is the same allocation, so callers can tell reuse from recomputation.
    fn words(
        game: &Game,
        object: &str,
        compute: impl FnOnce() -> Result<String>,
    ) -> Arc<BTreeSet<String>> {
        memoized(
            game,
            game.locate(object).unwrap(),
            |facts| &mut facts.keywords,
            || compute().map(|word| Arc::new(BTreeSet::from([word]))),
        )
        .unwrap()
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
        let face = |current: &Game| {
            words(current, "source", || {
                current.object_type("source").map(str::to_owned)
            })
        };
        let first = face(&game);
        take_numbers(&mut game);
        assert!(Arc::ptr_eq(&face(&game), &first));
        let checkpoint = game.clone();
        game.object_mut("source")
            .unwrap()
            .state
            .set_face(1)
            .unwrap();
        assert_eq!(*face(&game), BTreeSet::from(["アミュレット".to_owned()]));
        let published = game.published_knowledge();
        game.restore_play_origin(checkpoint, published, None)
            .unwrap();
        assert_eq!(face(&game), first);
    }

    #[test]
    fn facts_that_read_numbering_hold_only_while_it_holds() {
        let mut game = game();
        let first = epoch_parity(&game).unwrap();
        // Another object's fact that hits the bound one is bound through it.
        let read = |current: &Game| {
            words(current, "other", || {
                Ok(epoch_parity(current)?.unwrap_or_default().to_owned())
            })
        };
        let initial = read(&game);
        assert!(Arc::ptr_eq(&read(&game), &initial));
        game.take_ir_epoch("epoch").unwrap();
        assert_ne!(read(&game), initial);
        assert_ne!(epoch_parity(&game), Ok(first));
    }

    #[test]
    fn a_caught_nested_panic_preserves_the_outer_dependency() {
        let mut game = game();
        let read = |current: &Game| {
            memoized(
                current,
                current.locate("source").unwrap(),
                |facts| &mut facts.object_type,
                || {
                    catch_unwind(AssertUnwindSafe(|| {
                        memoized(
                            current,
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
        let readers: [fn(&Game) -> String; 3] = [
            |game| format!("{:?}", game.state.ir_epoch),
            |game| (game.state.ir_epoch == Unfactored::new(0)).to_string(),
            |game| serde_json::to_string(&game.state.ir_epoch).unwrap(),
        ];
        for reader in readers {
            let mut game = game();
            let before = words(&game, "source", || Ok(reader(&game)));
            game.take_ir_epoch("epoch").unwrap();
            assert_ne!(words(&game, "source", || Ok(reader(&game))), before);
        }
    }

    #[test]
    fn an_ordinary_write_retires_facts_bound_to_numbering() {
        let mut game = game();
        let read = |current: &Game| {
            memoized(
                current,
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
                current,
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
        // Building a provider reads no number, so its fact survives new epochs.
        let source_fact = |current: &Game| {
            words(current, "source", || {
                current
                    .provider_execution("source", None)
                    .map(|_| "built".to_owned())
            })
        };
        let built = source_fact(&game);
        let read = |current: &Game| {
            memoized(
                current,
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
        assert!(Arc::ptr_eq(&source_fact(&game), &built));
        assert_eq!(read(&game), Ok(Some("included")));
    }
}
