//! Subscriptions outside a field card's own events: deck-to-cemetery moves and cemetery observers.
use super::*;

fn game(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "nonfield-auto",
    )
    .unwrap()
}

fn decks(initial: &mut Value) {
    for seat in ["P1", "P2"] {
        initial["players"][seat]["zones"]["deck"] = Value::Array(
            (0..6_u8)
                .map(|i| json!({"id":format!("{seat}-d{i}"),"card":"BP01-171"}))
                .collect(),
        );
    }
}

fn finish(game: &mut Game, mut step: CardPlay, pay: bool) {
    while let CardPlay::Awaiting(question) = step {
        let answer = match &question.domain {
            InputDomain::WardEntry { .. } => Answer::WardEntry(false),
            InputDomain::OptionalCost => Answer::OptionalCost(pay),
            InputDomain::Targets(domain) => {
                Answer::Targets(domain.members.iter().take(1).map(|m| m.handle).collect())
            }
            other => panic!("unexpected decision: {other:?}"),
        };
        step = game
            .answer_internal_card(question.actor, question.token, answer)
            .unwrap();
    }
}

/// Resolves every waiting ability and returns the public labels in order.
fn triggers(game: &mut Game, pay: bool) -> Vec<String> {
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
        let step = game
            .answer_internal_card(question.actor, question.token, Answer::Pending(options[0].handle))
            .unwrap();
        finish(game, step, pay);
    }
    labels
}

fn play(game: &mut Game, id: &str, seat: u32) -> Vec<String> {
    let step = game
        .play_internal_card(id, PlayerId { seat })
        .unwrap();
    finish(game, step, true);
    triggers(game, true)
}

#[test]
fn bp05_029_gains_attack_for_each_opponent_card_milled_on_your_turn() {
    let mut initial = draw_position();
    decks(&mut initial);
    initial["players"]["P1"]["zones"]["hand"] = json!([
        {"id":"source","card":"BP05-029"},{"id":"thief","card":"BP10-031"}
    ]);
    let mut game = game(&initial);
    let labels = play(&mut game, "source", 1);
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(state["P2"]["cemetery"], json!(["P2-d0"]), "its fanfare mills one");
    assert_eq!(state["objects"]["source"]["power"], 2_u8);
    assert!(labels.iter().any(|label| label.starts_with("Move deck to cemetery of player 2")));
    play(&mut game, "thief", 1);
    let after = game.projection(View::Referee).unwrap();
    assert_eq!(after["P2"]["cemetery"].as_array().unwrap().len(), 3);
    assert_eq!(after["objects"]["source"]["power"], 4_u8, "two milled cards, two triggers");
}

#[test]
fn bp05_029_ignores_its_own_deck_and_the_opponent_turn() {
    for (active, mill) in [("P1", "P1"), ("P2", "P2")] {
        let mut initial = draw_position();
        decks(&mut initial);
        initial["turn"]["active"] = json!(active);
        initial["players"]["P1"]["zones"]["field"] = json!([{"id":"source","card":"BP05-029"}]);
        initial["players"][mill]["zones"]["hand"] = json!([{"id":"miller","card":"CP03-093"}]);
        let mut game = game(&initial);
        play(&mut game, "miller", if mill == "P1" { 1 } else { 2 });
        let state = game.projection(View::Referee).unwrap();
        assert_eq!(state[mill]["cemetery"].as_array().unwrap().len(), 1);
        assert_eq!(state["objects"]["source"]["power"], 1_u8, "{mill} milled on {active}'s turn");
    }
}

#[test]
fn cemetery_entry_observers_reject_their_own_entry_and_other_bodies() {
    let source = inputs().2["authors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|author| author["input"]["card_no"] == "BP07-041")
        .unwrap();
    let mut candidate = source["input"].clone();
    lowerer().lower_current(&candidate).unwrap();
    let face = candidate["tree"]["cards"]["BP07-041"]["faces"]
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
        .unwrap()
        .clone();
    // A card in the cemetery never observes its own entry to the field.
    let mut itself = auto;
    itself["auto"]["on"]["enter_field"] = json!({"ref":"this"});
    let mut other = candidate.clone();
    set_auto(&mut other, itself);
    assert_eq!(lowerer().lower_current(&other).unwrap_err().code, "unsupported_construct");
}

fn set_auto(candidate: &mut Value, auto: Value) {
    let face = candidate["tree"]["cards"]["BP07-041"]["faces"]
        .as_object_mut()
        .unwrap()
        .values_mut()
        .next()
        .unwrap();
    let slot = face["abilities"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|ability| ability.get("auto").is_some())
        .unwrap();
    *slot = auto;
}
