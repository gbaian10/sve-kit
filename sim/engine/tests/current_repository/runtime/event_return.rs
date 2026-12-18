use super::event_cemetery::{
    finish_checks, move_material, move_named, position, prepared, resolve_event,
};
use super::*;

#[test]
fn may_printings_deal_damage_after_their_own_field_return() {
    for number in ["BP01-012", "BP01-P02", "ETD03-007"] {
        for (from, to, expected) in [
            (ZoneKind::Field, OwnerZone::Hand, true),
            (ZoneKind::Field, OwnerZone::Cemetery, false),
            (ZoneKind::Cemetery, OwnerZone::Hand, false),
        ] {
            let mut initial = position(number, "P1", "movement-unit", "P1", "field");
            if from == ZoneKind::Cemetery {
                initial["players"]["P1"]["zones"]["field"] = json!([]);
                initial["players"]["P1"]["zones"]["cemetery"] =
                    json!([{"id":"source","card":number}]);
            }
            let mut game = prepared(&initial, move_named(from, to, "ベビーエルフ・メイ"));
            activate(&mut game, "P1");
            finish_checks(&mut game);
            resolve_event(&mut game, number, usize::from(expected));
            let state = game.projection(View::Referee).unwrap();
            assert_eq!(state["objects"]["enemy"]["damage"], u8::from(expected));
            if expected {
                assert!(
                    state["P1"]["hand"]
                        .as_array()
                        .unwrap()
                        .contains(&json!("source"))
                );
            }
        }
    }
}

#[test]
fn gerbera_bear_printings_heal_only_for_allied_field_returns() {
    for number in ["BP03-009", "BP03-P02", "ETD03-003"] {
        for (side, from, to, expected) in [
            ("P1", ZoneKind::Field, OwnerZone::Hand, true),
            ("P2", ZoneKind::Field, OwnerZone::Hand, false),
            ("P1", ZoneKind::Cemetery, OwnerZone::Hand, false),
            ("P1", ZoneKind::Field, OwnerZone::Cemetery, false),
        ] {
            let mut initial = position(
                number,
                "P1",
                "movement-unit",
                side,
                if from == ZoneKind::Field {
                    "field"
                } else {
                    "cemetery"
                },
            );
            initial["players"]["P1"]["leader"]["life"] = json!(10_u8);
            let mut game = prepared(&initial, move_material(from, to));
            activate(&mut game, "P1");
            finish_checks(&mut game);
            resolve_event(&mut game, number, usize::from(expected));
            assert_eq!(
                game.projection(View::Referee).unwrap()["P1"]["leader"]["life"],
                10_u8 + u8::from(expected)
            );
        }
    }
}
