//! Board face identity and disclosure come from authority readers, never UI guesses.

#![allow(
    clippy::panic,
    clippy::wildcard_enum_match_arm,
    reason = "Fixture assertions can panic and pattern checks only handle the expected variants."
)]

use serde_json::{Value, json};
extern crate alloc;

use alloc::sync::Arc;
use std::sync::OnceLock;
use sve_engine::catalog::Catalog;
use sve_engine::game::Game;
use sve_engine::game::player::Viewer;
use sve_engine::game::player::observation::{
    BoardTotals, CardObservation, Observation, ObservedZone, Relationship, RelationshipKind,
    SideTotals, Stats,
};
use sve_engine::policy::{board_material, material};

#[expect(
    clippy::unwrap_used,
    reason = "Invalid synthetic setup or a missing fixture card must fail the test."
)]
fn catalog() -> Arc<Catalog> {
    static CATALOG: OnceLock<Arc<Catalog>> = OnceLock::new();
    Arc::clone(CATALOG.get_or_init(|| {
        let snapshot = ["base", "evolved", "secret-a", "secret-b", "charm"]
            .into_iter()
            .map(|number| {
                let kind = if number == "charm" {
                    "アミュレット"
                } else {
                    "フォロワー"
                };
                let face = json!({
                    "name":number,"card_class":"ニュートラル","card_type":kind,
                    "cost":"1","power":"2","hp":"3","traits":[],"text":null,"sections":[]
                });
                let faces = if number == "base" {
                    let reverse = json!({
                        "name":"back","card_class":"ニュートラル","card_type":"フォロワー",
                        "cost":"1","power":"2","hp":"3","traits":["reverse trait"],
                        "text":null,"sections":[]
                    });
                    vec![face, reverse]
                } else {
                    vec![face]
                };
                json!({"number":number,"faces":faces}).to_string()
            })
            .collect::<Vec<_>>()
            .join("\n");
        let cards = ["base", "evolved", "secret-a", "secret-b", "charm"]
            .into_iter()
            .map(|number| (number.to_owned(), json!({"status":"complete"})))
            .collect::<serde_json::Map<_, _>>();
        let document = json!({"format":1_u8,"kind":"fixture_cards","cards":cards});
        Arc::new(
            Catalog::from_fixture_documents(
                &snapshot,
                "{\"format\":1,\"kind\":\"keyword_registry\",\"rule_names\":{}}",
                &[("synthetic.yaml".into(), document.to_string())],
            )
            .unwrap(),
        )
    }))
}

fn position(secret: &str) -> Value {
    json!({
        "turn":{"active":"P1","first_player":"P1","elapsed_turns":{"P1":3,"P2":2},"phase":"main"},
        "players":{
            "P1":{"leader":{"class":"ニュートラル","life":20},"pp":{"current":2,"max":2},"ep":0,"sep":0,"zones":{
                "field":[{"id":"physical-base","card":"base","state":{"evolved_with":"physical-evolved"}}],
                "evolution":[{"id":"physical-evolved","card":"evolved"}],
                "hand":[{"id":"own-hand","card":"base"}]
            }},
            "P2":{"leader":{"class":"ニュートラル","life":20},"pp":{"current":2,"max":2},"ep":0,"sep":0,"zones":{
                "hand":[{"id":"opponent-secret","card":secret}],
                "evolve_deck":[{"id":"face-down-evolve","card":"evolved"}]
            }}
        }
    })
}

#[expect(
    clippy::unwrap_used,
    reason = "Invalid synthetic setup or a missing fixture card must fail the test."
)]
fn game(position: &Value) -> Game {
    Game::new(
        catalog(),
        position,
        &Value::Null,
        &Value::Null,
        "board-faces",
    )
    .unwrap()
}

#[expect(
    clippy::unwrap_used,
    reason = "Invalid synthetic setup or a missing fixture card must fail the test."
)]
fn card(observation: &Observation, player: Viewer, zone: ObservedZone) -> &CardObservation {
    &observation
        .players
        .iter()
        .find(|view| view.player == player)
        .unwrap()
        .zones
        .iter()
        .find(|view| view.kind == zone)
        .unwrap()
        .cards
        .first()
        .unwrap()
        .card
}

#[test]
fn physical_printing_stays_separate_from_evolved_characteristics() {
    let game = game(&position("secret-a"));
    for viewer in [Viewer::P1, Viewer::P2] {
        let observed = game.observe(viewer).unwrap();
        let base = card(&observed, Viewer::P1, ObservedZone::Field);
        assert_eq!(base.physical.card, "base");
        assert_eq!(base.physical.face, 0);
        assert_eq!(base.properties.card, "evolved");
        assert_eq!(base.properties.face, 0);
        assert!(base.public);
        assert!(base.face_up);
        let evolution = card(&observed, Viewer::P1, ObservedZone::Evolution);
        assert_eq!(evolution.physical.card, "evolved");
        assert_ne!(base.handle, evolution.handle);
    }
}

#[test]
fn private_faces_are_known_only_to_their_viewer_and_queries_stay_read_only() {
    let first = game(&position("secret-a"));
    let second = game(&position("secret-b"));
    let before = first.digest().unwrap();
    let first_observation = first.observe(Viewer::P1).unwrap();
    assert_eq!(first_observation, second.observe(Viewer::P1).unwrap());
    assert_eq!(first_observation, first.observe(Viewer::P1).unwrap());
    assert_eq!(first.digest().unwrap(), before);
    let first_hand = card(&first_observation, Viewer::P1, ObservedZone::Hand);
    assert!(!first_hand.public);
    assert!(!first_hand.face_up);
    let own = first.observe(Viewer::P2).unwrap();
    let other_own = second.observe(Viewer::P2).unwrap();
    let second_hand = card(&own, Viewer::P2, ObservedZone::Hand);
    assert_eq!(second_hand.physical.card, "secret-a");
    assert!(!second_hand.public);
    assert_ne!(
        second_hand.physical,
        card(&other_own, Viewer::P2, ObservedZone::Hand).physical
    );
    let evolve = card(&own, Viewer::P2, ObservedZone::EvolveDeck);
    assert!(!evolve.public);
    assert!(!evolve.face_up);
}

#[test]
fn restored_reverse_face_uses_its_own_facts_only_for_the_authorized_viewer() {
    let original = game(&position("secret-a"));
    let mut stored = serde_json::to_value(&original).unwrap();
    stored["state"]["objects"]["own-hand"]["state"]["face"] = json!(1_u8);
    let restored: Game = serde_json::from_value(stored.clone()).unwrap();
    let owner = restored.observe(Viewer::P1).unwrap();
    let hand = card(&owner, Viewer::P1, ObservedZone::Hand);
    assert_eq!(*hand.properties.names, ["back"]);
    assert_eq!(*hand.properties.traits, ["reverse trait"]);
    let opponent = restored.observe(Viewer::P2).unwrap();
    assert_eq!(opponent, original.observe(Viewer::P2).unwrap());
    assert_eq!(serde_json::to_value(restored).unwrap(), stored);
}

#[test]
fn setup_uses_only_recognized_object_state_fields() {
    let mut initial = position("secret-a");
    let expected = game(&initial).digest().unwrap();
    for patch in [Value::Null, json!({}), json!({"fixture_extension": true})] {
        initial["players"]["P1"]["zones"]["hand"][0]["state"] = patch;
        assert_eq!(game(&initial).digest().unwrap(), expected);
    }
}

#[test]
fn malformed_object_state_or_facing_stops_setup() {
    for (field, value) in [
        ("state", json!({"face": "unknown"})),
        ("state", json!("unknown")),
        ("face_up", json!("unknown")),
    ] {
        let mut broken = position("secret-a");
        broken["players"]["P1"]["zones"]["field"][0][field] = value;
        Game::new(catalog(), &broken, &Value::Null, &Value::Null, "malformed").unwrap_err();
    }
}

#[test]
fn save_round_trip_preserves_missing_face_and_null_evolution_link() {
    let original = game(&position("secret-a"));
    let mut saved = serde_json::to_value(&original).unwrap();
    let state = &mut saved["state"]["objects"]["own-hand"]["state"];
    assert_eq!(state["face"], 0_u64);
    assert!(state.get("evolved_with").is_none());
    state.as_object_mut().unwrap().remove("face");
    state["evolved_with"] = Value::Null;
    saved["state"]["objects"]["opponent-secret"]["state"]["face"] = Value::Null;

    let restored: Game = serde_json::from_value(saved.clone()).unwrap();
    assert_eq!(serde_json::to_value(restored).unwrap(), saved);
}

#[test]
fn object_state_preserves_nullable_fields_and_rejects_malformed_patches() {
    let mut patched = position("secret-a");
    patched["players"]["P1"]["zones"]["field"][0]["state"] = json!({
        "acted": true, "damage": 2_i64, "hp": null, "face_up": true,
        "evolved_with": "physical-evolved",
        "counters": {"sample_counter": 3_u64}
    });
    let patched = game(&patched);
    let mut save = serde_json::to_value(patched).unwrap();
    let state = &mut save["state"]["objects"]["physical-base"]["state"];
    assert_eq!(state["acted"], true);
    assert_eq!(state["damage"], 2_i64);
    assert_eq!(state["hp"], Value::Null);
    assert_eq!(state["counters"], json!({"sample_counter": 3_u64}));

    let state = state.as_object_mut().unwrap();
    state.remove("acted");
    state.insert("attacks_this_turn".into(), Value::Null);
    let restored = serde_json::from_value::<Game>(save.clone()).unwrap();
    assert_eq!(serde_json::to_value(restored).unwrap(), save);

    let mut null_state = save.clone();
    null_state["state"]["objects"]["physical-base"]["state"] = Value::Null;
    serde_json::from_value::<Game>(null_state).unwrap_err();

    for (key, value) in [
        ("fixture_extension", json!({"note": "unknown"})),
        ("max_hp", json!(u64::MAX)),
        ("links", json!({"出走": ["material", null]})),
        ("counters", json!({"sample_counter":"three"})),
    ] {
        let mut malformed = save.clone();
        malformed["state"]["objects"]["physical-base"]["state"][key] = value;
        serde_json::from_value::<Game>(malformed).unwrap_err();
    }
}

#[test]
fn turn_and_room_keep_explicit_null_and_omitted_fields() {
    let mut initial = position("secret-a");
    initial["turn"] = json!({
        "active":"P1", "elapsed_turns":{"P1":3_u64}, "phase":null, "extra_turns":[]
    });
    initial["room"] = json!({"open_decklists":null, "comment":"fixture"});
    let original = game(&initial);
    let saved = serde_json::to_value(&original).unwrap();
    assert_eq!(saved["state"]["turn"], initial["turn"]);
    assert_eq!(saved["state"]["room"], initial["room"]);
    let restored: Game = serde_json::from_value(saved.clone()).unwrap();
    assert_eq!(restored.digest().unwrap(), original.digest().unwrap());
    assert_eq!(serde_json::to_value(&restored).unwrap(), saved);
    let turn = restored.observe(Viewer::P1).unwrap().turn;
    assert_eq!(turn.active, Some(Viewer::P1));
    assert_eq!(turn.first_player, None);
    assert_eq!(turn.phase, None);
    assert_eq!(turn.elapsed_turns, [3, 0]);

    let mut invalid = saved;
    invalid["state"]["turn"]["elapsed_turns"]["P2"] = json!("zero");
    serde_json::from_value::<Game>(invalid).unwrap_err();
}

#[test]
fn null_turn_is_kept_and_observation_reports_it() {
    let mut initial = position("secret-a");
    initial["turn"] = Value::Null;
    let original = game(&initial);
    let saved = serde_json::to_value(&original).unwrap();
    assert_eq!(saved["state"]["turn"], Value::Null);
    let restored: Game = serde_json::from_value(saved.clone()).unwrap();
    assert_eq!(restored.digest().unwrap(), original.digest().unwrap());
    assert_eq!(serde_json::to_value(&restored).unwrap(), saved);
    restored.observe(Viewer::P1).unwrap_err();
}

#[test]
fn partial_pp_keeps_the_known_amount_but_cannot_be_observed() {
    let mut initial = position("secret-a");
    initial["players"]["P1"]["pp"] = json!({"current": 5_i64});
    let original = game(&initial);
    let saved = serde_json::to_value(&original).unwrap();
    assert_eq!(
        saved["state"]["players"]["P1"]["pp"],
        json!({"current": 5_i64})
    );
    let restored: Game = serde_json::from_value(saved).unwrap();
    assert_eq!(restored.digest().unwrap(), original.digest().unwrap());
    for viewer in [Viewer::P1, Viewer::P2] {
        restored.observe(viewer).unwrap_err();
    }
}

#[test]
fn save_keeps_anonymous_order_and_resource_fields() {
    let mut initial = position("secret-a");
    initial["players"]["P2"]["zones"]["hand"] = json!([
        {"filler":2_u64},
        {"id":"opponent-secret","card":"secret-a"},
        {"filler":1_u64}
    ]);
    let original = game(&initial);
    let digest = original.digest().unwrap();
    let saved = serde_json::to_value(original).unwrap();
    let stored = &saved["state"]["players"]["P2"];
    assert_eq!(
        stored["zones"]["hand"],
        json!([{"filler":2_u64}, "opponent-secret", {"filler":1_u64}])
    );
    assert_eq!(stored["pp"], initial["players"]["P2"]["pp"]);
    let mut extra_pp = saved.clone();
    extra_pp["state"]["players"]["P2"]["pp"]["annotation"] = Value::Null;
    serde_json::from_value::<Game>(extra_pp).unwrap_err();
    let mut extra_filler = saved.clone();
    extra_filler["state"]["players"]["P2"]["zones"]["hand"][0]["annotation"] = Value::Null;
    serde_json::from_value::<Game>(extra_filler).unwrap_err();
    let mut extra_seat = saved.clone();
    extra_seat["state"]["players"]["P3"] = stored.clone();
    serde_json::from_value::<Game>(extra_seat).unwrap_err();
    let mut unknown_zone = saved.clone();
    unknown_zone["state"]["players"]["P2"]["zones"]["graveyard"] = json!([]);
    serde_json::from_value::<Game>(unknown_zone).unwrap_err();

    let restored: Game = serde_json::from_value(saved.clone()).unwrap();
    assert_eq!(restored.digest().unwrap(), digest);
    assert_eq!(serde_json::to_value(&restored).unwrap(), saved);
    for viewer in [Viewer::P1, Viewer::P2] {
        let observation = restored.observe(viewer).unwrap();
        let hand = observation.players[1]
            .zones
            .iter()
            .find(|zone| zone.kind == ObservedZone::Hand)
            .unwrap();
        assert_eq!(hand.count, 4);
        let positions = hand.cards.iter().map(|card| card.position);
        if viewer == Viewer::P2 {
            assert!(positions.eq([Some(2_u64)]));
        } else {
            assert_eq!(positions.count(), 0);
        }
    }
}

#[test]
fn another_seats_private_knowledge_does_not_change_disclosure_metadata() {
    let original = game(&position("secret-a"));
    let mut saved = serde_json::to_value(&original).unwrap();
    let own_handle = saved["state"]["knowledge"]["P1"]["handles"]["own-hand"].clone();
    saved["state"]["knowledge"]["P2"]["located"]
        .as_array_mut()
        .unwrap()
        .push(json!("own-hand"));
    saved["state"]["knowledge"]["P2"]["handles"]["own-hand"] = own_handle;
    let changed: Game = serde_json::from_value(saved).unwrap();
    assert!(
        original.observe(Viewer::P1).unwrap() == changed.observe(Viewer::P1).unwrap(),
        "opponent knowledge must not change authorized metadata"
    );
}

#[test]
fn face_memory_keeps_observed_ordinals_and_deduplicates_physical_copies() {
    let mut initial = position("secret-a");
    initial["players"]["P1"]["zones"]["hand"] = json!([
        {"id":"copy-a","card":"base","state":{"face":1_u64}},
        {"id":"copy-b","card":"base","state":{"face":1_u64}}
    ]);
    let observed = game(&initial).observe(Viewer::P1).unwrap();
    let faces = observed
        .remembered
        .iter()
        .filter(|memory| memory.card == "base" && memory.owner == Viewer::P1)
        .map(|memory| memory.face)
        .collect::<Vec<_>>();
    assert_eq!(faces, vec![0, 1]);
    assert_eq!(
        card(&observed, Viewer::P1, ObservedZone::Hand)
            .physical
            .face,
        1
    );
}

#[test]
fn an_evolved_face_index_does_not_relabel_the_physical_base() {
    let mut initial = position("secret-a");
    initial["players"]["P1"]["zones"]["field"][0]["state"]["face"] = json!(1_u64);
    initial["players"]["P1"]["zones"]["evolution"] = json!([
        {"id":"physical-evolved","card":"base","state":{"face":1_u64}}
    ]);
    initial["players"]["P1"]["zones"]["hand"] = json!([]);
    let game = game(&initial);
    for viewer in [Viewer::P1, Viewer::P2] {
        let observed = game.observe(viewer).unwrap();
        let base = card(&observed, Viewer::P1, ObservedZone::Field);
        assert_eq!(base.physical.face, 0);
        assert_eq!(base.properties.face, 1);
        let form = card(&observed, Viewer::P1, ObservedZone::Evolution);
        assert_eq!(form.physical.face, 1);
        assert_ne!(base.handle, form.handle);
        let remembered = observed
            .remembered
            .iter()
            .filter(|memory| memory.card == "base" && memory.owner == Viewer::P1)
            .map(|memory| memory.face)
            .collect::<Vec<_>>();
        assert_eq!(remembered, vec![0, 1]);
    }
}

#[test]
fn evolve_deck_missing_facing_defaults_to_private_and_face_down() {
    let original = game(&position("secret-a"));
    let mut saved = serde_json::to_value(&original).unwrap();
    saved["state"]["objects"]["face-down-evolve"]["state"]
        .as_object_mut()
        .unwrap()
        .remove("face_up");
    let restored: Game = serde_json::from_value(saved).unwrap();
    let observation = restored.observe(Viewer::P2).unwrap();
    let form = card(&observation, Viewer::P2, ObservedZone::EvolveDeck);
    assert!(!form.face_up);
    assert!(!form.public);
}

#[test]
fn board_capacities_follow_movement_limits_without_inventing_other_limits() {
    let game = game(&position("secret-a"));
    let before = game.digest().unwrap();
    for viewer in [Viewer::P1, Viewer::P2] {
        let observation = game.observe(viewer).unwrap();
        for player in &observation.players {
            for zone in &player.zones {
                let expected = match zone.kind {
                    ObservedZone::Field | ObservedZone::Ex => Some(5),
                    ObservedZone::Deck
                    | ObservedZone::EvolveDeck
                    | ObservedZone::Hand
                    | ObservedZone::Cemetery
                    | ObservedZone::Banish
                    | ObservedZone::Resolution
                    | ObservedZone::Evolution
                    | ObservedZone::Race
                    | ObservedZone::Drive
                    | ObservedZone::Trigger
                    | ObservedZone::Equipment
                    | ObservedZone::LimitBreak => None,
                };
                assert_eq!(zone.capacity, expected);
            }
        }
        assert!(observation.attack.is_none());
    }
    assert_eq!(game.digest().unwrap(), before);
}

#[expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "A malformed synthetic save must fail the fixture."
)]
fn attacking_game(target: &str) -> Value {
    let original = game(&position("secret-a"));
    let mut saved = serde_json::to_value(&original).unwrap();
    let generation = saved["state"]["objects"]["physical-base"]["generation"].clone();
    saved["state"]["flow"] = json!({
        "kind":"battle", "attacker":"physical-base", "attacker_generation":generation,
        "target":target, "target_generation":generation
    });
    saved
}

#[test]
fn battle_causes_preserve_packet_bytes_and_reject_unknown_shapes() {
    let missing = attacking_game("P2.leader");
    let mut saved = missing.clone();
    let causes = [
        Value::Null,
        json!({"event":"original:e17"}),
        json!({"effect":{"execution":1_u64}}),
        json!({"decision":"n1"}),
        json!({"rule":"11.6.1"}),
    ];
    for cause in causes {
        saved["state"]["flow"]["cause"] = cause;
        let old_bytes = serde_json::to_vec(&saved).unwrap();
        let restored: Game = serde_json::from_slice(&old_bytes).unwrap();
        assert_eq!(
            serde_json::to_vec(&serde_json::to_value(restored).unwrap()).unwrap(),
            old_bytes
        );
    }
    for cause in [
        json!({"event":"original:e17","fixture_note":"extra"}),
        json!("unknown"),
    ] {
        saved["state"]["flow"]["cause"] = cause;
        serde_json::from_value::<Game>(saved.clone()).unwrap_err();
    }
    let restored: Game = serde_json::from_value(missing.clone()).unwrap();
    assert_eq!(serde_json::to_value(restored).unwrap(), missing);
}

#[test]
fn board_attack_rejects_missing_required_participants_and_generations() {
    for key in ["attacker", "attacker_generation", "target"] {
        let mut saved = attacking_game("P2.leader");
        saved["state"]["flow"].as_object_mut().unwrap().remove(key);
        let damaged: Game = serde_json::from_value(saved).unwrap();
        for viewer in [Viewer::P1, Viewer::P2] {
            assert_eq!(
                damaged.observe(viewer).unwrap_err().to_string(),
                "invalid: player observation unavailable"
            );
        }
    }
    for target in ["missing-physical-id", "unknown.leader"] {
        let damaged: Game = serde_json::from_value(attacking_game(target)).unwrap();
        damaged.observe(Viewer::P1).unwrap_err();
    }
    let mut saved = attacking_game("physical-base");
    saved["state"]["flow"]["target_generation"] = Value::Null;
    let damaged: Game = serde_json::from_value(saved).unwrap();
    damaged.observe(Viewer::P1).unwrap_err();
}

#[test]
fn board_attack_never_relinks_to_a_new_generation_of_either_participant() {
    for key in ["attacker_generation", "target_generation"] {
        let mut saved = attacking_game("physical-base");
        let current = saved["state"]["flow"][key].as_u64().unwrap();
        saved["state"]["flow"][key] = json!(current + 1);
        let stale: Game = serde_json::from_value(saved).unwrap();
        for viewer in [Viewer::P1, Viewer::P2] {
            assert!(stale.observe(viewer).unwrap().attack.is_none());
        }
    }
}

#[test]
fn board_attack_requires_field_zones_even_when_the_frozen_generations_still_match() {
    for attacker_left in [true, false] {
        let mut saved = attacking_game(if attacker_left {
            "P2.leader"
        } else {
            "own-hand"
        });
        let generation = saved["state"]["objects"]["own-hand"]["generation"].clone();
        if attacker_left {
            saved["state"]["flow"]["attacker"] = json!("own-hand");
            saved["state"]["flow"]["attacker_generation"] = generation;
        } else {
            saved["state"]["flow"]["target_generation"] = generation;
        }
        let outside_field: Game = serde_json::from_value(saved).unwrap();
        let before = outside_field.digest().unwrap();
        for viewer in [Viewer::P1, Viewer::P2] {
            assert!(outside_field.observe(viewer).unwrap().attack.is_none());
        }
        assert_eq!(outside_field.digest().unwrap(), before);
    }
}

#[test]
fn board_attack_requires_current_viewer_authority_for_each_card_endpoint() {
    let mut saved = attacking_game("physical-base");
    saved["state"]["knowledge"]["P2"]["located"]
        .as_array_mut()
        .unwrap()
        .retain(|id| id != "physical-base");
    let damaged: Game = serde_json::from_value(saved).unwrap();
    let before = damaged.digest().unwrap();
    assert!(damaged.observe(Viewer::P1).unwrap().attack.is_some());
    damaged.observe(Viewer::P2).unwrap_err();
    assert_eq!(damaged.digest().unwrap(), before);
}

#[test]
fn board_relationships_require_both_current_viewer_endpoints() {
    let original = game(&position("secret-a"));
    for hidden in ["physical-base", "physical-evolved"] {
        let mut saved = serde_json::to_value(&original).unwrap();
        saved["state"]["knowledge"]["P2"]["located"]
            .as_array_mut()
            .unwrap()
            .retain(|id| id != hidden);
        let changed: Game = serde_json::from_value(saved).unwrap();
        assert_eq!(
            original.observe(Viewer::P1).unwrap(),
            changed.observe(Viewer::P1).unwrap()
        );
        assert_eq!(
            changed.observe(Viewer::P2).unwrap().relationships,
            Vec::<Relationship>::new()
        );
    }
    let observed = original.observe(Viewer::P1).unwrap();
    assert_eq!(observed.relationships.len(), 1);
    let relationship = &observed.relationships[0];
    assert_eq!(relationship.kind, RelationshipKind::Evolution);
    assert_eq!(
        relationship.from,
        card(&observed, Viewer::P1, ObservedZone::Evolution).handle
    );
    assert_eq!(
        relationship.to,
        card(&observed, Viewer::P1, ObservedZone::Field).handle
    );
}

#[test]
fn board_relationship_visibility_follows_a_restored_embedded_id() {
    // A restored save can embed an ID naming another table entry; visibility follows that ID.
    let mut initial = position("secret-a");
    initial["players"]["P1"]["zones"]["field"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"other-base","card":"base"}));
    let mut saved = serde_json::to_value(game(&initial)).unwrap();
    saved["state"]["objects"]["physical-base"]["id"] = json!("other-base");
    saved["state"]["knowledge"]["P1"]["located"]
        .as_array_mut()
        .unwrap()
        .retain(|id| id != "physical-base");
    let restored: Game = serde_json::from_value(saved).unwrap();
    let observed = restored.observe(Viewer::P1).unwrap();
    // The original key's own card is no longer located, so the only field card is the other one.
    assert_eq!(
        observed.relationships,
        [Relationship {
            kind: RelationshipKind::Evolution,
            from: card(&observed, Viewer::P1, ObservedZone::Evolution)
                .handle
                .clone(),
            to: card(&observed, Viewer::P1, ObservedZone::Field)
                .handle
                .clone(),
        }]
    );
}

#[test]
fn board_relationships_filter_hidden_categories_before_dispatch() {
    let mut initial = position("secret-a");
    initial["players"]["P1"]["zones"]["field"][0]["state"] = json!({});
    initial["players"]["P1"]["zones"]["evolution"] = json!([]);
    let baseline = game(&initial).observe(Viewer::P1).unwrap();
    for kind in ["hidden-unknown-kind", "different-hidden-kind"] {
        initial["players"]["P1"]["zones"]["field"][0]["state"]["links"] =
            json!({kind:["opponent-secret"]});
        assert_eq!(game(&initial).observe(Viewer::P1).unwrap(), baseline);
    }
    initial["players"]["P1"]["zones"]["field"][0]["state"]["links"] =
        json!({"visible-unknown-kind":["own-hand"]});
    assert_eq!(
        game(&initial).observe(Viewer::P1).unwrap_err().to_string(),
        "invalid: player observation unavailable"
    );
}

#[test]
fn board_relationships_sort_visible_handles_and_preserve_distinct_copies() {
    let mut observations = Vec::new();
    for (base_ids, form_ids) in [
        (["z-base", "a-base"], ["z-form", "a-form"]),
        (["a-base", "z-base"], ["a-form", "z-form"]),
    ] {
        let mut initial = position("secret-a");
        initial["players"]["P1"]["zones"]["field"] = json!([
            {"id":base_ids[0],"card":"base","state":{"evolved_with":form_ids[0]}},
            {"id":base_ids[1],"card":"base","state":{"evolved_with":form_ids[1]}}
        ]);
        initial["players"]["P1"]["zones"]["evolution"] = json!([
            {"id":form_ids[0],"card":"evolved"}, {"id":form_ids[1],"card":"evolved"}
        ]);
        let game = game(&initial);
        let before = game.digest().unwrap();
        let observed = [
            game.observe(Viewer::P1).unwrap(),
            game.observe(Viewer::P2).unwrap(),
        ];
        for viewer in &observed {
            let relationships = &viewer.relationships;
            assert_eq!(relationships.len(), 2);
            assert!(relationships[0] < relationships[1]);
            assert_ne!(relationships[0].from, relationships[1].from);
            assert_ne!(relationships[0].to, relationships[1].to);
            let text = format!("{relationships:?}");
            for id in ["z-base", "a-base", "z-form", "a-form"] {
                assert!(!text.contains(id));
            }
        }
        assert_eq!(game.digest().unwrap(), before);
        observations.push(observed);
    }
    assert_eq!(observations[0], observations[1]);
}

#[test]
fn board_relationships_require_resource_association_authority_beyond_stored_ids() {
    for (kind, zone) in [("出走", "race"), ("憑依", "drive")] {
        let mut initial = position("secret-a");
        initial["players"]["P1"]["zones"]["field"][0]["state"] =
            json!({"links":{kind:["unproven-resource"]}});
        initial["players"]["P1"]["zones"]["evolution"] = json!([]);
        initial["players"]["P1"]["zones"][zone] =
            json!([{"id":"unproven-resource","card":"evolved"}]);
        let game = game(&initial);
        for viewer in [Viewer::P1, Viewer::P2] {
            let observed = game.observe(viewer).unwrap();
            assert_eq!(observed.relationships, Vec::<Relationship>::new());
            assert_ne!(
                card(&observed, Viewer::P1, ObservedZone::Field)
                    .handle
                    .as_str(),
                ""
            );
            assert_eq!(
                observed.players[0]
                    .zones
                    .iter()
                    .find(|entry| entry.kind
                        == if zone == "race" {
                            ObservedZone::Race
                        } else {
                            ObservedZone::Drive
                        })
                    .unwrap()
                    .cards
                    .len(),
                1
            );
        }
    }
}

#[test]
fn board_material_reads_only_what_the_seat_may_see() {
    let board = |hand: Value, deck: &str, unseen: Option<&str>| {
        let mut initial = position("secret-a");
        initial["players"]["P1"]["zones"]["field"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"own-charm","card":"charm"}));
        initial["players"]["P2"]["zones"]["hand"] = hand;
        initial["players"]["P2"]["zones"]["deck"] = json!([{"id":"opponent-deck","card":deck}]);
        initial["players"]["P2"]["zones"]["field"] =
            json!([{"id":"opponent-follower","card":"secret-b"}]);
        let Some(unseen) = unseen else {
            return game(&initial);
        };
        initial["players"]["P2"]["zones"]["field"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":unseen,"card":"secret-a"}));
        let mut saved = serde_json::to_value(game(&initial)).unwrap();
        // A field card whose place this seat never learned, which only its authority could count.
        saved["state"]["knowledge"]["P1"]["located"]
            .as_array_mut()
            .unwrap()
            .retain(|id| id != unseen);
        serde_json::from_value::<Game>(saved).unwrap()
    };
    let first = board(
        json!([{"id":"opponent-secret","card":"secret-a"},{"filler":2_u64}]),
        "secret-a",
        None,
    );
    let second = board(
        json!([
            {"id":"opponent-secret","card":"secret-b"},
            {"id":"opponent-other","card":"charm"},
            {"id":"opponent-third","card":"base"}
        ]),
        "charm",
        Some("opponent-unseen"),
    );
    let stats = Some(Stats { attack: 2, life: 3 });
    let seen = first.observe_board_totals(Viewer::P1).unwrap();
    assert_eq!(
        seen,
        BoardTotals {
            viewer: Viewer::P1,
            sides: [
                SideTotals {
                    life: 20,
                    hand: 1,
                    field: vec![stats, None],
                },
                SideTotals {
                    life: 20,
                    hand: 3,
                    field: vec![stats],
                },
            ],
        }
    );
    assert_eq!(second.observe_board_totals(Viewer::P1).unwrap(), seen);
    for game in [&first, &second] {
        for viewer in [Viewer::P1, Viewer::P2] {
            assert_eq!(
                board_material(&game.observe_board_totals(viewer).unwrap()),
                material(&game.observe(viewer).unwrap())
            );
        }
    }
}
