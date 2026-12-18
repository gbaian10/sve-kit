use super::event_cemetery::{move_material, position, prepared};
use super::*;

#[test]
fn failed_field_or_spell_payment_does_not_produce_a_play_occurrence() {
    for material in ["movement-unit", "played-spell"] {
        let mut initial = position("CP02-016", "P1", material, "P1", "ex");
        initial["players"]["P1"]["pp"]["current"] = json!(0_u8);
        let mut game = prepared(
            &initial,
            move_material(ZoneKind::Field, OwnerZone::Cemetery),
        );
        let error = game
            .play_internal_card("material", PlayerId { seat: 1 })
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("insufficient PP for whole-card payment"),
            "the counterexample must fail at the actual payment boundary"
        );
        assert!(
            game.internal_pending_choice().unwrap().is_none(),
            "failed payment is not a committed play"
        );
        let after = game.projection(View::Referee).unwrap();
        assert_eq!(after["P1"]["pp"]["current"], 0_u8);
        assert!(
            after["P1"]["ex"]
                .as_array()
                .unwrap()
                .contains(&json!("material")),
            "failed payment keeps the actual card in its original EX zone"
        );
    }
}
