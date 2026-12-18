
use super::ability_combinations::{
    decision_answer, finish, loaded, position, view,
};
use super::*;

fn choose_only_search_candidate(game: &mut Game, play: CardPlay, number: &str) {
    let question = awaiting(play);
    let InputDomain::Search(domain) = &question.domain else {
        panic!("expected a search candidate list");
    };
    assert_eq!(
        domain.cards.len(),
        1,
        "the search must offer exactly one eligible follower"
    );
    assert_eq!(
        domain.cards[0].card, number,
        "the offered follower must meet the printed Quick and cost requirements"
    );
    let accepted = game
        .answer_internal_card(
            question.actor,
            question.token,
            decision_answer(&question.domain, &[]),
        )
        .unwrap();
    finish(game, Some(accepted), &[]);
}

#[test]
fn katalina_fanfare_enters_a_cost_one_quick_follower_and_creates_water() {
    let mut initial = position("CP05-111", "hand");
    initial["players"]["P1"]["zones"]["deck"] = json!([
        {"id":"over-budget","card":"CP05-103"},
        {"id":"quick-spell","card":"BP01-098"},
        {"id":"quick-amulet","card":"BP20-103"},
        {"id":"eligible","card":"CP05-089"}
    ]);
    let mut game = loaded(&initial);
    let search = enter_with_fanfare(&mut game, "CP05-111");
    choose_only_search_candidate(&mut game, search, "CP05-089");
    let state = view(&game);
    assert!(
        state["P1"]["field"]
            .as_array()
            .unwrap()
            .contains(&json!("eligible"))
    );
    let id = state["P1"]["ex"][0].as_str().unwrap();
    assert_eq!(state["objects"][id]["card"], "CP05-T10");
}
