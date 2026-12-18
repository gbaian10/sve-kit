use super::event_cemetery::finish_checks;
use super::*;
use sve_engine::game::internal::{DecisionView, SearchAnswer};

fn game(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "printed-grouped-search",
    )
    .unwrap()
}

fn position(number: &str, zone: &str, pp: u8) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["pp"] = json!({"current":pp,"max":pp});
    initial["players"]["P1"]["zones"][zone] = json!([{"id":"source","card":number}]);
    initial
}

fn awaiting(play: CardPlay) -> DecisionView {
    let CardPlay::Awaiting(q) = play else {
        panic!("the complete printed ability requires a decision")
    };
    q
}

fn search(board: &mut Game, picks: [bool; 2]) -> CardPlay {
    let q = awaiting(
        board
            .play_internal_card("source", PlayerId { seat: 1 })
            .unwrap(),
    );
    assert!(
        board.internal_decision(View::P2).is_none(),
        "opponent cannot see private search handles"
    );
    let InputDomain::Search(domain) = &q.domain else {
        panic!("same grouped search")
    };
    let names = ["BP09-027", "BP09-028"];
    let groups = domain.groups.as_ref().unwrap();
    assert_eq!(groups.len(), 2, "the two named cards belong to one Search");
    let answers = names
        .iter()
        .zip(picks)
        .map(|(number, take)| {
            if !take {
                return vec![];
            }
            domain
                .cards
                .iter()
                .find(|card| card.card == *number)
                .map(|card| vec![card.handle])
                .unwrap_or_default()
        })
        .collect();
    board
        .answer_internal_card(
            q.actor,
            q.token,
            Answer::Search(SearchAnswer::Grouped(answers)),
        )
        .unwrap()
}

#[test]
fn both_printings_may_find_only_magnus_or_neither_even_with_imera_in_the_deck() {
    for number in ["BP09-024", "BP09-P08"] {
        for picks in [[false, true], [false, false]] {
            let mut initial = position(number, "hand", 5);
            initial["players"]["P1"]["zones"]["deck"] = json!([
                {"id":"imera","card":"BP09-027"},{"id":"magnus","card":"BP09-028"}
            ]);
            let mut board = game(&initial);
            let play = search(&mut board, picks);
            resolved(play);
            finish_checks(&mut board);
            let state_5 = board.projection(View::Referee).unwrap();
            assert_eq!(
                state_5["P1"]["field"].as_array().unwrap().len(),
                usize::from(picks[1]),
                "Q1165 allows not finding an available named card"
            );
            assert_eq!(
                state_5["objects"]["imera"]["power"], 4_u8,
                "declined Imera stays unmodified"
            );
            assert_eq!(
                state_5["objects"]["magnus"]["power"],
                if picks[1] { 3_u8 } else { 2_u8 },
                "only an actual Magnus entry receives the buff"
            );
        }
    }
}
