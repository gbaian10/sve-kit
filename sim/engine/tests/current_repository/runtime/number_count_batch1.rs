use super::*;

fn printings(number: &str) -> Vec<String> {
    let card = &selection().current[number].card_id;
    selection()
        .current
        .iter()
        .filter(|(_, selected)| &selected.card_id == card)
        .map(|(printing, _)| printing.clone())
        .collect()
}

fn position(number: &str) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":number}]);
    initial["players"]["P1"]["zones"]["deck"] =
        json!([{"id":"draw1","card":"BP01-037"},{"id":"draw2","card":"BP01-037"}]);
    initial["players"]["P2"]["zones"]["deck"] = json!([{"id":"opponent-draw","card":"BP01-037"}]);
    initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"BP01-037","state":{"hp":15_u8,"max_hp":15_u8,"power":0_u8,"acted":true}}]);
    initial
}

fn new_game(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "number-count-batch1",
    )
    .unwrap()
}

fn finish(game: &mut Game, mut play: CardPlay) -> CardPlay {
    while let CardPlay::Awaiting(q) = play {
        let answer = match &q.domain {
            InputDomain::Targets(domain) => Answer::Targets(vec![
                domain
                    .members
                    .iter()
                    .find(|member| member.card.as_deref() == Some("BP01-037"))
                    .unwrap_or(&domain.members[0])
                    .handle,
            ]),
            InputDomain::CostMaterials(domain) => {
                Answer::CostMaterials(vec![domain.members[0].handle])
            }
            InputDomain::WardEntry { .. } => Answer::WardEntry(false),
            InputDomain::OptionalCost => Answer::OptionalCost(true),
            _ => panic!("unexpected batch decision"),
        };
        play = game.answer_internal_card(q.actor, q.token, answer).unwrap();
    }
    play
}

fn trigger(game: &mut Game) {
    let q = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &q.domain else {
        panic!("printed pending trigger")
    };
    assert_eq!(options.len(), 1, "exactly one printed trigger is pending");
    let play = game
        .answer_internal_card(q.actor, q.token, Answer::Pending(options[0].handle))
        .unwrap();
    resolved(finish(game, play));
    game.resume_internal_card().unwrap();
}

#[test]
fn windy_dragon_newt_heals_by_its_current_remaining_life_when_attacking() {
    for printing in printings("BP15-068") {
        let mut initial = position(&printing);
        initial["players"]["P1"]["leader"]["life"] = json!(10_u8);
        initial["players"]["P1"]["zones"]["hand"] = json!([]);
        initial["players"]["P1"]["zones"]["field"] = json!([{"id":"source","card":printing,"state":{"hp":3_u8,"max_hp":4_u8,"damage":1_u8}}]);
        let mut game = new_game(&initial);
        game.internal_rule_action(&json!({"do":"attack","attacker":"source","target":"enemy"}))
            .unwrap();
        trigger(&mut game);
        assert_eq!(
            game.projection(View::Referee).unwrap()["P1"]["leader"]["life"],
            13_u8
        );
    }
}
