use super::*;
const PLAYER: PlayerId = PlayerId { seat: 1 };

fn printings(number: &str) -> Vec<String> {
    let card_id = &selection().current[number].card_id;
    selection()
        .current
        .iter()
        .filter(|(_, card)| &card.card_id == card_id)
        .map(|(printing, _)| printing.clone())
        .collect()
}
fn position() -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["deck"] = json!([{"id":"draw","card":"BP01-037"}]);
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
        "number-count-arithmetic",
    )
    .unwrap()
}
fn finish(game: &mut Game, mut play: CardPlay) {
    while let CardPlay::Awaiting(q) = play {
        let answer = match &q.domain {
            InputDomain::Targets(domain) => Answer::Targets(vec![
                domain
                    .members
                    .iter()
                    .find(|member| member.card.as_deref() == Some("BP01-037"))
                    .unwrap()
                    .handle,
            ]),
            InputDomain::WardEntry { .. } => Answer::WardEntry(false),
            _ => panic!("unexpected arithmetic decision"),
        };
        play = game.answer_internal_card(q.actor, q.token, answer).unwrap();
    }
    resolved(play);
}

#[test]
fn blitz_adds_two_even_with_no_pawns_and_ignores_opposing_and_ex_pawns() {
    for printing in printings("BP03-053") {
        for count in [0_u8, 2, 4] {
            let mut initial = position();
            initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":printing}]);
            let mut field: Vec<Value> = (0..count)
                .map(|i| json!({"id":format!("pawn{i}"),"card":"BP03-T03"}))
                .collect();
            field.push(json!({"id":"ordinary","card":"BP01-037"}));
            initial["players"]["P1"]["zones"]["field"] = json!(field);
            initial["players"]["P1"]["zones"]["ex"] = json!([{"id":"outside","card":"BP03-T03"}]);
            initial["players"]["P2"]["zones"]["field"]
                .as_array_mut()
                .unwrap()
                .push(json!({"id":"opposing","card":"BP03-T03"}));
            let mut game = new_game(&initial);
            let play = game.play_internal_card("source", PLAYER).unwrap();
            finish(&mut game, play);
            let state = game.projection(View::Referee).unwrap();
            assert_eq!(
                state["objects"]["enemy"]["damage"],
                count + 2,
                "printed X is allied field pawn count plus two, including Q480 zero case"
            );
            assert_eq!(
                state["P1"]["pp"]["current"], 9_u8,
                "the real spell pays its printed PP cost"
            );
        }
    }
}
