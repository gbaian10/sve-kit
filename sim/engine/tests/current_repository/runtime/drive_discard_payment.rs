use super::*;
use sve_engine::game::player::{Input, QuestionPurpose, Waiting};

fn drive_payment(hand: Value) -> (Game, CardPlay) {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"source","card":"CP03-101"}]);
    initial["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"point","card":"CSD03a-017"}]);
    initial["players"]["P1"]["zones"]["hand"] = hand;
    initial["players"]["P1"]["zones"]["deck"] =
        json!([{"id":"first","card":"BP01-037"},{"id":"second","card":"BP01-037"}]);
    let mut game = seeded(&initial, "drive-discard");
    let ability = selection().current["CP03-101"]
        .program
        .card()
        .abilities
        .iter()
        .find(|ability| {
            matches!(
                ability.node.source.origin,
                AbilityOrigin::Keyword {
                    keyword: KeywordId::Ride,
                    ..
                }
            )
        })
        .unwrap()
        .node
        .id;
    let CardPlay::Awaiting(ride) = game
        .activate_internal_card("source", ability, PlayerId { seat: 1 })
        .unwrap()
    else {
        panic!("Ride payment")
    };
    resolved(
        game.answer_internal_card(
            ride.actor,
            ride.token,
            Answer::ResourceEntryPayment {
                materials: vec![0],
                use_ep: false,
            },
        )
        .unwrap(),
    );
    game.resume_internal_card().unwrap();
    let pending = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &pending.domain else {
        panic!("Drive trigger")
    };
    let play = game
        .answer_internal_card(
            pending.actor,
            pending.token,
            Answer::Pending(options[0].handle),
        )
        .unwrap();
    (game, play)
}

#[test]
fn cp03_101_filters_its_private_drive_payment_before_drawing() {
    let (mut game, play) = drive_payment(
        json!([{"id":"material","card":"CP03-101"},{"id":"other","card":"BP01-037"}]),
    );
    let CardPlay::Awaiting(payment) = play else {
        panic!("optional discard payment")
    };
    let before = game.projection(View::Referee).unwrap();
    assert_eq!(before["objects"]["source"]["power"], 3_u8);
    assert_eq!(before["P1"]["deck"], json!(["first", "second"]));
    assert_eq!(payment.domain, InputDomain::OptionalCost);
    let CardPlay::Awaiting(material) = game
        .answer_internal_card(payment.actor, payment.token, Answer::OptionalCost(true))
        .unwrap()
    else {
        panic!("hand materials")
    };
    assert!(game.internal_decision(View::P2).is_none());
    let Input::Question(question) = game.input(Viewer::P1) else {
        panic!("payer's player question")
    };
    assert_eq!(question.purpose, QuestionPurpose::ResolutionChoice);
    let InputDomain::CostMaterials(candidates) = &material.domain else {
        panic!("private hand cost")
    };
    assert_eq!(candidates.members.len(), 1);
    assert_eq!(candidates.members[0].card.as_deref(), Some("CP03-101"));
    resolved(
        game.answer_internal_card(
            material.actor,
            material.token,
            Answer::CostMaterials(vec![candidates.members[0].handle]),
        )
        .unwrap(),
    );
    let after = game.projection(View::Referee).unwrap();
    assert_eq!(after["P1"]["cemetery"], json!(["material"]));
    assert_eq!(after["P1"]["hand"], json!(["other", "first", "second"]));
}

#[test]
fn cp03_101_keeps_the_payment_stop_with_an_ineligible_hand_and_skips_it_with_no_hand() {
    let (eligible, _) = drive_payment(json!([{"id":"material","card":"CP03-101"}]));
    let (mut game, play) = drive_payment(json!([{"id":"material","card":"BP01-037"}]));
    let payment = question(play);
    assert_eq!(payment.domain, InputDomain::OptionalCost);
    let waiting = Input::Waiting(Waiting {
        actor: Viewer::P1,
        dice: None,
    });
    assert_eq!(game.input(Viewer::P2), waiting);
    assert_eq!(eligible.input(Viewer::P2), waiting);
    assert_eq!(game.observe(Viewer::P2).unwrap(), eligible.observe(Viewer::P2).unwrap());
    resolved(
        game.answer_internal_card(payment.actor, payment.token, Answer::OptionalCost(true))
            .unwrap(),
    );
    let unpaid = game.projection(View::Referee).unwrap();
    assert_eq!(unpaid["P1"]["hand"], json!(["material"]));
    assert_eq!(unpaid["P1"]["cemetery"], json!([]));
    assert_eq!(unpaid["P1"]["deck"], json!(["first", "second"]));
    assert_eq!(unpaid["objects"]["source"]["power"], 3_u8);

    let (empty, skipped) = drive_payment(json!([]));
    resolved(skipped);
    let empty_hand = empty.projection(View::Referee).unwrap();
    assert_eq!(empty_hand["P1"]["hand"], json!([]));
    assert_eq!(empty_hand["P1"]["deck"], json!(["first", "second"]));
    assert_eq!(empty_hand["objects"]["source"]["power"], 3_u8);
}
