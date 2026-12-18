//! Abilities active outside the hand-and-field defaults: EX triggers and Advance activations.
use super::*;

fn game(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "active-zone",
    )
    .unwrap()
}

fn finish(game: &mut Game, mut step: CardPlay) {
    while let CardPlay::Awaiting(question) = step {
        let answer = match &question.domain {
            InputDomain::WardEntry { .. } => Answer::WardEntry(false),
            InputDomain::CostMaterials(domain) => Answer::CostMaterials(
                domain.members.iter().take(1).map(|m| m.handle).collect(),
            ),
            other => panic!("unexpected decision: {other:?}"),
        };
        step = game
            .answer_internal_card(question.actor, question.token, answer)
            .unwrap();
    }
}

#[test]
fn cp04_007_triggers_when_it_is_placed_into_ex() {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":"BP01-084"}]);
    initial["players"]["P1"]["zones"]["deck"] =
        json!([{"id":"anemone","card":"CP04-007"},{"id":"rest","card":"BP01-171"}]);
    let mut game = game(&initial);
    let step = game.play_internal_card("source", actor()).unwrap();
    finish(&mut game, step);
    let mut labels = Vec::new();
    loop {
        if game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
            game.resume_internal_card().unwrap();
        }
        let Some(question) = game.internal_pending_choice().unwrap() else {
            break;
        };
        let InputDomain::Pending(options) = &question.domain else {
            panic!("pending ability expected")
        };
        labels.push(options[0].event.clone());
        let answered = game
            .answer_internal_card(question.actor, question.token, Answer::Pending(options[0].handle))
            .unwrap();
        finish(&mut game, answered);
    }
    // The waiting source is in EX, so the public label must not point at the field.
    assert_eq!(labels.last().map(String::as_str), Some("EnterEx while source at slot 1"));
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(state["P1"]["ex"], json!(["anemone"]));
    assert_eq!(state["P2"]["leader"]["life"], 19_u8, "its EX ability damages the opponent");
    assert_eq!(state["P1"]["leader"]["life"], 21_u8, "and heals its own leader");
}

#[test]
fn ex_zone_movement_abilities_observe_only_their_own_arrival() {
    let source = inputs().2["authors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|author| author["input"]["card_no"] == "CP04-007")
        .unwrap();
    let mut candidate = source["input"].clone();
    lowerer().lower_current(&candidate).unwrap();
    let face = candidate["tree"]["cards"]["CP04-007"]["faces"]
        .as_object_mut()
        .unwrap()
        .values_mut()
        .next()
        .unwrap();
    let auto = face["abilities"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|ability| ability.get("auto").is_some())
        .unwrap();
    // Watching any card enter EX would need a different observer set.
    auto["auto"]["on"]["placed_ex"] = json!({"who":"self"});
    assert_eq!(
        lowerer().lower_current(&candidate).unwrap_err().code,
        "unsupported_construct"
    );
}
