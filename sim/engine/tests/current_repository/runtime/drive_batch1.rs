use super::*;

fn position(number: &str) -> Value {
    let mut initial = drive::position(number, number, 3);
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"source","card":number}]);
    initial["players"]["P1"]["zones"]["evolution"] = json!([]);
    initial
}

fn single(game: &mut Game, number: &str) {
    let result = resolved(drive::attack(game, number));
    assert_eq!(
        result
            .progress
            .facts
            .iter()
            .filter(|fact| matches!(fact, Fact::DriveChecked(_)))
            .count(),
        1_usize,
        "Single Drive completes exactly one actual revealed check"
    );
    assert_eq!(
        game.projection(View::Referee).unwrap()["P1"]["deck"],
        json!(["second", "third", "tail", "first"]),
        "one check moves only the initial top to the bottom"
    );
}

#[test]
fn csd03a_003_and_all_printings_drive_once_but_do_not_evolve_from_normal_play() {
    for number in ["CSD03a-003", "CSD03a-SL03"] {
        let mut game = drive::drive_game(&position(number), &Value::Null);
        single(&mut game, number);
        let mut initial = position(number);
        initial["players"]["P1"]["zones"]["field"] = json!([]);
        initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":number}]);
        initial["players"]["P1"]["zones"]["evolve_deck"] =
            json!([{"id":"form","card":"CSD03a-004"}]);
        let mut played = drive::drive_game(&initial, &Value::Null);
        assert!(matches!(
            played
                .play_internal_card("source", PlayerId { seat: 1 })
                .unwrap(),
            CardPlay::Entered(_)
        ));
        let q = played.internal_pending_choice().unwrap().unwrap();
        let InputDomain::Pending(options) = &q.domain else {
            panic!("printed conditional Fanfare")
        };
        resolved(
            played
                .answer_internal_card(q.actor, q.token, Answer::Pending(options[0].handle))
                .unwrap(),
        );
        let view = played.projection(View::Referee).unwrap();
        assert_eq!(
            view["P1"]["evolve_deck"],
            json!(["form"]),
            "normal play cannot satisfy ability entry"
        );
        assert_eq!(view["objects"]["source"]["evolved_with"], Value::Null);
        assert_eq!(view["P1"]["pp"]["current"], 7_u8);
    }
}
