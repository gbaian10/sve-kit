use super::admission_bp_cp_fixture::{evolve, game, play, position};
use super::*;

#[test]
fn cp02_037_captures_the_selected_ex_cost_then_plays_it_free_and_uses_its_activation() {
    let mut initial = position("CP02-036");
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"discard","card":"BP01-171"}]);
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"source","card":"CP02-036"}]);
    initial["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"form","card":"CP02-037"}]);
    initial["players"]["P1"]["zones"]["ex"] = json!([{"id":"candidate","card":"BP01-037"}]);
    initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"BP01-037"}]);
    let mut board = game(&initial);
    evolve(&mut board, "form", 2);
    assert_eq!(
        board.projection(View::Referee).unwrap()["P1"]["leader"]["life"],
        15_u8
    );
    play(&mut board, "candidate");
    assert_eq!(
        board.projection(View::Referee).unwrap()["P1"]["pp"]["current"],
        8_u8
    );
    admission_bp_cp_fixture::activate(&mut board, "CP02-037");
    let state = board.projection(View::Referee).unwrap();
    assert_eq!(state["P2"]["cemetery"], json!(["enemy"]));
    assert_eq!(state["P1"]["cemetery"], json!(["discard"]));
    assert_eq!(state["objects"]["source"]["acted"], true);
}
