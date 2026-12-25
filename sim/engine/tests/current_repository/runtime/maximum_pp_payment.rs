use super::*;
use super::union_burst_batch1::pending;

#[test]
fn phoenix_empress_spends_maximum_pp_to_return_acted() {
    let mut initial = position_with_source("BP06-058", "field");
    initial["players"]["P1"]["pp"] = json!({"current":1_i64,"max":1_i64});
    let mut game = with_producer(
        &initial,
        Action::Destroy {
            objects: subjects(),
        },
    );
    drop(activate(&mut game, "P1"));
    finish_checks(&mut game);
    drop(resolve_pending_card(&mut game, "BP06-058"));
    finish_checks(&mut game);

    let after = game.projection(View::Referee).unwrap();
    assert_eq!(after["P1"]["pp"]["max"], 0_i64);
    assert_eq!(after["P1"]["pp"]["current"], 0_i64);
    assert_eq!(after["P1"]["field"], json!(["source"]));
    assert_eq!(after["objects"]["source"]["acted"], true);
}

#[test]
fn phoenix_empress_stays_in_the_cemetery_without_a_payment_question_at_zero_maximum_pp() {
    let mut initial = position_with_source("BP08-105", "hand");
    initial["players"]["P2"]["pp"] = json!({"current":0_u8,"max":0_u8});
    initial["players"]["P2"]["zones"]["field"] = json!([{"id":"empress","card":"BP06-058"}]);
    let mut game = game(&initial);
    assert!(matches!(game.play_internal_card("source", actor()).unwrap(), CardPlay::Entered(_)));
    let target = question(pending(&mut game, "BP08-105"));
    let InputDomain::Targets(domain) = &target.domain else {
        panic!("Sylvia's Fanfare target");
    };
    assert_eq!(domain.members.len(), 1);
    resolved(game.answer_internal_card(
        target.actor,
        target.token,
        Answer::Targets(vec![domain.members[0].handle]),
    ).unwrap());
    resolved(pending(&mut game, "BP06-058"));
    finish_checks(&mut game);

    let after = game.projection(View::Referee).unwrap();
    assert_eq!(after["P2"]["pp"]["max"], 0_u8);
    assert_eq!(after["P2"]["cemetery"], json!(["empress"]));
    assert!(game.internal_pending_choice().unwrap().is_none());
}
