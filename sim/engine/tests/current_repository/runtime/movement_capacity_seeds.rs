use super::*;
use sve_engine::game::internal::DecisionView;

fn question(play: CardPlay) -> DecisionView {
    let CardPlay::Awaiting(choice) = play else {
        panic!("printed seed question")
    };
    choice
}
fn pending(game: &mut Game, card: &str) -> CardPlay {
    let q = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &q.domain else {
        panic!("printed occurrence")
    };
    let handle = options
        .iter()
        .find(|option| option.card == card)
        .unwrap()
        .handle;
    game.answer_internal_card(q.actor, q.token, Answer::Pending(handle))
        .unwrap()
}
fn finish(game: &mut Game, mut play: CardPlay, take: usize, accept: bool) {
    while let CardPlay::Awaiting(q) = play {
        let answer = match &q.domain {
            InputDomain::OptionalCost => Answer::OptionalCost(accept),
            InputDomain::CostMaterials(domain) => Answer::CostMaterials(
                domain
                    .members
                    .iter()
                    .take(1)
                    .map(|member| member.handle)
                    .collect(),
            ),
            InputDomain::Targets(domain) => Answer::Targets(
                domain
                    .members
                    .iter()
                    .take(take)
                    .map(|member| member.handle)
                    .collect(),
            ),
            InputDomain::SearchPartition(domain) => Answer::SearchPartition(
                domain
                    .cards
                    .iter()
                    .take(usize::try_from(domain.cardinality.minimum.0).unwrap())
                    .map(|card| card.handle)
                    .collect(),
            ),
            InputDomain::Order(cards) => {
                Answer::Order(cards.iter().rev().map(|card| card.handle).collect())
            }
            InputDomain::WardEntry { .. } => Answer::WardEntry(false),
            other => panic!("unexpected printed seed choice {other:?}"),
        };
        play = game.answer_internal_card(q.actor, q.token, answer).unwrap();
    }
    assert!(
        matches!(play, CardPlay::Resolved(_) | CardPlay::Cancelled),
        "printed ability completes or its head fee is declined"
    );
    game.resume_internal_card().unwrap();
}
fn old_ex(free: usize) -> Value {
    json!(
        (0..5_usize.saturating_sub(free))
            .map(|i| json!({"id":format!("old-ex-{i}"),"card":"BP01-171"}))
            .collect::<Vec<_>>()
    )
}

#[test]
fn bp22_110_looks_allocates_one_ex_arrival_returns_all_others_and_observes_the_zero_cost_goblin() {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":"BP22-110"}]);
    initial["players"]["P1"]["zones"]["ex"] = old_ex(1);
    initial["players"]["P1"]["zones"]["deck"] = json!([
        {"id":"goblin-a","card":"BP01-171"},{"id":"goblin-b","card":"BP01-171"},
        {"id":"wrong","card":"BP01-037"},{"id":"costly","card":"BP22-110"},{"id":"last","card":"BP01-037"}
    ]);
    initial["players"]["P2"]["zones"]["field"] =
        json!([{"id":"enemy","card":"BP01-037","state":{"hp":10_u8}}]);
    let mut game = game(&initial);
    assert!(
        matches!(
            game.play_internal_card("source", PlayerId { seat: 1 })
                .unwrap(),
            CardPlay::Entered(_)
        ),
        "the emperor enters without observing itself"
    );
    let look = question(pending(&mut game, "BP22-110"));
    let InputDomain::Targets(domain) = &look.domain else {
        panic!("private looked goblin choice")
    };
    let handles = domain
        .members
        .iter()
        .filter(|member| member.card.as_deref() == Some("BP01-171"))
        .map(|member| member.handle)
        .collect::<Vec<_>>();
    assert_eq!(handles.len(), 2);
    let capacity = question(
        game.answer_internal_card(look.actor, look.token, Answer::Targets(handles))
            .unwrap(),
    );
    let InputDomain::SearchPartition(allocation) = &capacity.domain else {
        panic!("private EX allocation")
    };
    assert_eq!(allocation.cards.len(), 2);
    assert!(
        allocation.cards.iter().all(|card| card.object.is_none()),
        "private looked cards have no public physical identity"
    );
    let moved = game
        .answer_internal_card(
            capacity.actor,
            capacity.token,
            Answer::SearchPartition(vec![allocation.cards[0].handle]),
        )
        .unwrap();
    finish(&mut game, moved, 1, true);
    let state = game.projection(View::Referee).unwrap();
    let arrival = state["P1"]["ex"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        ["goblin-a", "goblin-b"].contains(&arrival.as_str()),
        "one of the selected goblins arrives"
    );
    assert_eq!(
        state["P1"]["deck"].as_array().unwrap().len(),
        4,
        "the unallocated selected card joins the other bottom cards"
    );
    assert!(
        !state["P1"]["deck"]
            .as_array()
            .unwrap()
            .contains(&json!(arrival))
    );
    assert!(
        matches!(
            game.play_internal_card(&arrival, PlayerId { seat: 1 })
                .unwrap(),
            CardPlay::Entered(_)
        ),
        "the successful EX arrival has zero play cost"
    );
    let damage = pending(&mut game, "BP22-110");
    finish(&mut game, damage, 1, true);
    let final_state = game.projection(View::Referee).unwrap();
    assert_eq!(final_state["P1"]["pp"]["current"], 5_u8);
    assert_eq!(
        final_state["objects"]["enemy"]["hp"], 8_u8,
        "the other goblin entry triggers the printed observer"
    );
}
