use super::*;
use crate::catalog::Catalog;
use crate::game::internal::{Context, DecisionToken, DecisionView, OrderCard};
use crate::game::player::observation as native_cost;
use crate::game::player::{CardOption, Command, Input, ObjectHandle, SubmissionKind};
use crate::game::turn_state::{EndStage, Flow};
use crate::ir::{Binding, DecisionId, ExecutionId, Generation, Program, ReceiptId, ScopeId};
use alloc::sync::Arc;
use serde_json::{Value, json};

fn game_in(zone: &str) -> Game {
    let snapshot = json!({"number":"unit","faces":[{"name":"unit","card_class":"ニュートラル","card_type":"フォロワー","cost":"0","power":"1","hp":"1","traits":[],"text":null,"sections":[]}]}).to_string();
    let registry = json!({"format":1_u8,"kind":"keyword_registry","rule_names":{}}).to_string();
    let document =
        json!({"format":1_u8,"kind":"fixture_cards","cards":{"unit":{"status":"complete"}}})
            .to_string();
    let catalog = Arc::new(
        Catalog::from_fixture_documents(&snapshot, &registry, &[("unit.yaml".into(), document)])
            .unwrap(),
    );
    let mut initial = json!({"history":"explicit","turn":{"active":"P1","first_player":"P1","phase":"main","elapsed_turns":{"P1":3_u8,"P2":2_u8}},"players":{"P1":{"leader":{"class":"ニュートラル","life":20_u8},"pp":{"current":1_u8,"max":1_u8},"ep":0_u8,"sep":0_u8,"zones":{"field":[{"id":"s","card":"unit"}]}},"P2":{"leader":{"class":"ニュートラル","life":20_u8},"pp":{"current":1_u8,"max":1_u8},"ep":0_u8,"sep":0_u8,"zones":{}}}});
    if zone != "field" {
        let cards = initial["players"]["P1"]["zones"]["field"].take();
        initial["players"]["P1"]["zones"]["field"] = json!([]);
        initial["players"]["P1"]["zones"][zone] = cards;
    }
    Game::new(
        catalog,
        &initial,
        &Value::Null,
        &Value::Null,
        "question-projection",
    )
    .unwrap()
}

fn game() -> Game {
    game_in("field")
}

/// The handle `viewer` receives for the game's only physical card.
fn received_handle(game: &Game, viewer: Viewer) -> ObjectHandle {
    let mut handles = game
        .observe(viewer)
        .unwrap()
        .players
        .into_iter()
        .flat_map(|player| player.zones)
        .flat_map(|zone| zone.cards)
        .map(|card| card.card.handle);
    let handle = handles.next().unwrap();
    assert!(handles.next().is_none(), "the game holds one physical card");
    handle
}

#[test]
fn restoring_a_public_deck_location_preserves_disclosure_with_new_handles() {
    let mut game = game_in("deck");
    let id = "s";
    let generation = game.object(id).unwrap().generation;
    let viewers = [Viewer::P1, Viewer::P2];
    for seat in ["P1", "P2"] {
        game.learn(seat, id, true).unwrap();
        let state = &mut *game.state;
        state
            .knowledge
            .get_mut(seat)
            .unwrap()
            .record_public_location(&state.objects, id, generation);
    }
    let checkpoint = game.clone();
    let original = viewers.map(|viewer| game.observed_card(viewer, id).unwrap());
    assert!(original.iter().all(|card| card.public));

    game.shuffle("P1", &[id.into()]).unwrap();
    for seat in ["P1", "P2"] {
        game.learn(seat, id, true).unwrap();
    }
    assert!(
        viewers
            .iter()
            .all(|&viewer| !game.observed_card(viewer, id).unwrap().public)
    );

    let published = game.published_knowledge();
    game.restore_player_state(checkpoint, &published).unwrap();
    for (viewer, previous) in viewers.into_iter().zip(original) {
        let restored = game.observed_card(viewer, id).unwrap();
        assert!(restored.public);
        assert_ne!(restored.handle, previous.handle);
    }
}

#[test]
fn nested_restore_retires_handles_without_publishing_a_concealed_declaration() {
    let mut game = game_in("deck");
    let origin = game.clone();
    let id = "s";
    let viewers = [Viewer::P1, Viewer::P2];
    for seat in ["P1", "P2"] {
        game.learn(seat, id, true).unwrap();
    }
    let nested = game.clone();
    let original = viewers.map(|viewer| game.observed_object_handle(viewer, id).unwrap());

    game.shuffle("P1", &[id.into()]).unwrap();
    for seat in ["P1", "P2"] {
        game.learn(seat, id, true).unwrap();
    }
    let temporary = viewers.map(|viewer| game.observed_object_handle(viewer, id).unwrap());
    let published = game.published_knowledge();
    game.restore_player_state(nested, &published).unwrap();
    let restored = viewers.map(|viewer| game.observed_object_handle(viewer, id).unwrap());

    for ((viewer, old), provisional) in viewers.into_iter().zip(&original).zip(&temporary) {
        drop(game.resolve_player_object(viewer, old).unwrap_err());
        drop(game.resolve_player_object(viewer, provisional).unwrap_err());
    }

    let concealed = game.published_knowledge().concealing("P1", &origin);
    game.restore_player_state(origin, &concealed).unwrap();
    let own = game.observe(Viewer::P1).unwrap();
    let other = game.observe(Viewer::P2).unwrap();
    assert_eq!(own.remembered.len(), 1);
    assert_eq!(other.remembered, []);

    let periods = original.into_iter().zip(temporary).zip(restored);
    for (viewer, ((old, provisional), replacement)) in viewers.into_iter().zip(periods) {
        drop(game.observed_object_handle(viewer, id).unwrap_err());
        game.learn(native_cost::seat(viewer), id, true).unwrap();
        for retired in [old, provisional, replacement] {
            drop(game.resolve_player_object(viewer, &retired).unwrap_err());
        }
        let current = game.observed_object_handle(viewer, id).unwrap();
        assert_eq!(game.resolve_player_object(viewer, &current).unwrap(), id);
    }
}

#[test]
fn saved_knowledge_checks_memories_and_seats() {
    let mut game = game_in("deck");
    game.learn("P1", "s", true).unwrap();
    let mut saved = serde_json::to_value(&game).unwrap();
    let known = &mut saved["state"]["knowledge"]["P2"];
    known["seen"]["s"] = json!({"id":"s","card":"unit","owner":"P1","from":"n0"});
    known["carried"] = json!([{"object":"s","from":"n0"}]);
    let restored: Game = serde_json::from_value(saved.clone()).unwrap();
    assert_eq!(serde_json::to_value(&restored).unwrap(), saved);

    let mut bad_origin = saved.clone();
    bad_origin["state"]["knowledge"]["P2"]["seen"]["s"]["from"] = json!(7_u8);
    drop(serde_json::from_value::<Game>(bad_origin).unwrap_err());
    let mut bad_memory = saved.clone();
    bad_memory["state"]["knowledge"]["P2"]["carried"][0]["note"] = json!(1_u8);
    drop(serde_json::from_value::<Game>(bad_memory).unwrap_err());

    // Knowledge is filed by the object table's slots, so it cannot name an object outside it.
    let mut unknown = saved.clone();
    unknown["state"]["knowledge"]["P1"]["seen"]["old"] =
        json!({"id":"old","card":"unit","owner":"P1","from":"n0"});
    drop(serde_json::from_value::<Game>(unknown).unwrap_err());

    let mut absent = saved.clone();
    absent["state"]["knowledge"]
        .as_object_mut()
        .unwrap()
        .remove("P2");
    let partial: Game = serde_json::from_value(absent.clone()).unwrap();
    assert_eq!(serde_json::to_value(&partial).unwrap(), absent);

    for (seat, value) in [
        ("P2", Value::Null),
        ("P3", saved["state"]["knowledge"]["P2"].clone()),
    ] {
        let mut malformed = saved.clone();
        malformed["state"]["knowledge"][seat] = value;
        drop(serde_json::from_value::<Game>(malformed).unwrap_err());
    }
}

fn execution(game: &mut Game) -> Execution {
    let identities = game.internal_identities().unwrap();
    game.card_execution(
        Context {
            source: "s".into(),
            generation: Generation(0),
            controller: Viewer::P1.player(),
        },
        identities,
    )
}

fn view(domain: InputDomain) -> DecisionView {
    DecisionView {
        token: DecisionToken {
            execution: ExecutionId(0),
            decision: DecisionId(0),
            epoch: 0,
        },
        actor: PlayerId { seat: 1 },
        domain,
    }
}

fn bounds() -> Cardinality {
    Cardinality {
        minimum: Nat(0),
        maximum: Some(Nat(1)),
    }
}

fn assert_persistent_fault(mut game: Game) {
    game.advance_player_input();
    for actor in [Viewer::P1, Viewer::P2] {
        assert_eq!(
            game.input(actor),
            Input::EngineFault,
            "A broken cached projection stops either viewer"
        );
    }
    let before = format!("{game:?}");
    game.advance_player_input();
    assert_eq!(
        format!("{game:?}"),
        before,
        "Reentering handoff cannot resume the corrupt question"
    );
    assert_eq!(
        game.submit_player(Viewer::P1, Command::Concede).kind,
        SubmissionKind::Applied,
        "Projection faults do not block concession"
    );
}

#[test]
fn player_projection_sparse_route_indices_are_not_renumbered_or_filled() {
    let mut game = game();
    let execution = execution(&mut game);
    let quotes = [0_u64, 2]
        .into_iter()
        .map(|index| ExchangeRouteChoice {
            index: Nat(index),
            cost: native_cost::CostSummary {
                basis: native_cost::QuoteBasis::BeforePayment,
                total_pp: None,
                groups: vec![],
                pending: vec![native_cost::PendingCost::Unavailable],
            },
        })
        .collect::<Vec<_>>();
    let shape = typed(
        &game,
        &execution,
        Viewer::P1,
        InputDomain::Integer(Cardinality {
            minimum: Nat(0),
            maximum: Some(Nat(2)),
        }),
        &Wait::ExchangeRoute {
            affordable: vec![0, 2],
            quotes: quotes.clone(),
        },
    )
    .unwrap();
    assert_eq!(
        shape,
        DecisionShape::ExchangeRoutes(quotes),
        "Route handles are the native affordable indices, including their gaps"
    );
}

#[test]
fn player_projection_card_lists_have_no_authority_object_field() {
    let mut game = game();
    let execution = execution(&mut game);
    let reference = execution.reference(&game, "s").unwrap();
    let links = super::super::CandidateLinks::capture(&game, &execution, [reference]).unwrap();
    let choices = game
        .player_cards(
            Viewer::P1,
            &[OrderCard {
                handle: 3,
                card: "printing".into(),
                name: "name".into(),
                object: Some("private-physical-object".into()),
            }],
            &[Some(reference)],
            &links,
        )
        .unwrap();
    let expected = received_handle(&game, Viewer::P1);
    assert_eq!(
        choices,
        vec![CardOption {
            handle: 3,
            card: "printing".into(),
            name: "name".into(),
            object: Some(expected),
            rules_names: None,
            original_cost: None,
        }]
    );
    assert!(
        !format!("{choices:?}").contains("private-physical-object"),
        "Authority identities cannot be represented by the DTO"
    );
}

#[test]
fn player_projection_waiting_viewer_does_not_build_the_private_shape() {
    let mut game = game();
    let identities = game.internal_identities().unwrap();
    let mut execution = game.card_execution(
        Context {
            source: "s".into(),
            generation: Generation(0),
            controller: Viewer::P1.player(),
        },
        identities,
    );
    execution.waiting = Some((
        view(InputDomain::BeforeDraw),
        Wait::May {
            body: Program {
                scope: ScopeId(1),
                steps: vec![],
            },
            binding: Binding::new(1, ScopeId(1)),
            receipt: ReceiptId(1),
        },
    ));
    game.typed = Some(Arc::new(execution));
    let before = format!("{game:?}");
    assert!(
        matches!(game.input(Viewer::P2), Input::Waiting(waiting) if waiting.actor == Viewer::P1 && waiting.dice.is_none()),
        "The nonactor does not evaluate a private malformed shape"
    );
    assert_eq!(
        format!("{game:?}"),
        before,
        "Reading a waiting summary does not change authority"
    );
    assert_persistent_fault(game);
}

#[test]
fn player_projection_pending_and_quota_caches_are_checked_at_handoff() {
    for quota in [false, true] {
        let mut game = game();
        let mut question = if quota {
            view(InputDomain::TriggerQuota(
                super::super::super::QuotaDomain {
                    candidates: vec![],
                    earlier: vec![],
                },
            ))
        } else {
            view(InputDomain::Integer(bounds()))
        };
        if quota {
            question.actor = PlayerId { seat: 3 };
        }
        game.card_runtime.control_mut().question = Some((question, vec![]));
        assert_persistent_fault(game);
    }
}

#[test]
fn player_projection_quick_cache_is_checked_at_handoff() {
    let mut game = game();
    game.state.flow = Flow::End {
        stage: EndStage::Quick,
    };
    game.internal_quick_choice().unwrap().unwrap();
    game.card_runtime
        .control
        .quick
        .as_mut()
        .unwrap()
        .view
        .domain = InputDomain::Integer(bounds());
    assert_persistent_fault(game);
}

#[test]
fn player_projection_candidate_links_do_not_rebind_after_shuffle_and_relearning() {
    use super::super::CandidateLinks;
    let mut game = game_in("deck");
    let execution = execution(&mut game);
    let reference = execution.reference(&game, "s").unwrap();
    let unknown = CandidateLinks::capture(&game, &execution, [reference]).unwrap();
    assert_eq!(
        unknown
            .observed(&game, Viewer::P1, Some(reference))
            .unwrap(),
        None
    );
    game.learn("P1", "s", true).unwrap();
    let original = received_handle(&game, Viewer::P1);
    let links = CandidateLinks::capture(&game, &execution, [reference]).unwrap();
    assert_eq!(
        links.observed(&game, Viewer::P1, Some(reference)).unwrap(),
        Some(original.clone())
    );
    assert_eq!(
        links.observed(&game, Viewer::P2, Some(reference)).unwrap(),
        None
    );
    assert_eq!(
        unknown
            .observed(&game, Viewer::P1, Some(reference))
            .unwrap(),
        None,
        "A candidate unknown at capture must not gain a link later"
    );
    game.shuffle("P1", &["s".into()]).unwrap();
    assert_eq!(game.object("s").unwrap().generation, reference.generation.0);
    assert_eq!(
        links.observed(&game, Viewer::P1, Some(reference)).unwrap(),
        None
    );
    game.learn("P1", "s", true).unwrap();
    let replacement = received_handle(&game, Viewer::P1);
    assert_ne!(replacement, original);
    let before = format!("{game:?}");
    for _ in 0..3_u8 {
        assert_eq!(
            links.observed(&game, Viewer::P1, Some(reference)).unwrap(),
            None,
            "The new Observation period cannot identify an old frozen candidate"
        );
    }
    assert_eq!(before, format!("{game:?}"));
    assert_eq!(
        CandidateLinks::capture(&game, &execution, [reference])
            .unwrap()
            .observed(&game, Viewer::P1, Some(reference))
            .unwrap(),
        Some(replacement)
    );
}

#[test]
fn player_projection_look_continuation_preserves_the_original_identification_period() {
    use super::super::CandidateLinks;
    use crate::ir::{
        Bool, Expr, ExtremumKind, MemberProjection, NumericProperty, ObjectReceipt,
        ReceiptReference, Selector,
    };
    let mut game = game_in("deck");
    let mut execution = execution(&mut game);
    let reference = execution.reference(&game, "s").unwrap();
    game.learn("P1", "s", true).unwrap();
    let links = CandidateLinks::capture(&game, &execution, [reference]).unwrap();
    execution.player_receipt_links.insert(ReceiptId(1), links);
    let receipt = Selector::ReceiptMembers {
        receipt: ObjectReceipt::Look {
            receipt: ReceiptReference::new(ReceiptId(1)),
        },
        projection: MemberProjection::Before,
    };
    let selector = Selector::Filter {
        input: Box::new(receipt),
        binding: Binding::new(2, ScopeId(0)),
        predicate: Box::new(Expr::Literal(Bool(true))),
    };
    let original = received_handle(&game, Viewer::P1);
    let current =
        CandidateLinks::for_selectors(&game, &execution, [reference], [&selector]).unwrap();
    assert_eq!(
        current
            .observed(&game, Viewer::P1, Some(reference))
            .unwrap(),
        Some(original.clone())
    );
    game.shuffle("P1", &["s".into()]).unwrap();
    game.learn("P1", "s", true).unwrap();
    let replacement = received_handle(&game, Viewer::P1);
    assert_ne!(replacement, original);
    // Target, Order and capacity Waits use this same source walk, without consumer classification.
    for continuation in [
        selector.clone(),
        Selector::Union {
            sets: vec![selector.clone()],
        },
        Selector::Difference {
            input: Box::new(selector.clone()),
            except: Box::new(Selector::Objects { objects: vec![] }),
        },
        Selector::Extremum {
            input: Box::new(selector.clone()),
            property: NumericProperty::OriginalCost,
            kind: ExtremumKind::Minimum,
        },
    ] {
        let continued_links =
            CandidateLinks::for_selectors(&game, &execution, [reference], [&continuation]).unwrap();
        assert_eq!(
            continued_links
                .observed(&game, Viewer::P1, Some(reference))
                .unwrap(),
            None
        );
    }
    execution
        .player_receipt_links
        .insert(ReceiptId(1), CandidateLinks::default());
    assert!(
        CandidateLinks::for_selectors(&game, &execution, [reference], [&selector]).is_err(),
        "A missing Look member cannot inherit the new period"
    );
    execution.player_receipt_links.clear();
    assert!(
        CandidateLinks::for_selectors(&game, &execution, [reference], [&selector]).is_err(),
        "Missing Look provenance must not fall back to the current period"
    );
}
