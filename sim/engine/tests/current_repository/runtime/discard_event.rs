use super::event_cemetery::finish_checks;
use super::event_subject_capture::prepared_program;
use super::*;

fn initial(card: &str, hand: bool) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["field"] = if hand {
        json!([])
    } else {
        json!([{"id":"source","card":card}])
    };
    initial["players"]["P1"]["zones"]["hand"] = if hand {
        json!([{"id":"source","card":card}])
    } else {
        json!([{"id":"h0","card":"subject-draw"},{"id":"h1","card":"subject-low"}])
    };
    initial["players"]["P1"]["zones"]["evolve_deck"] = json!([]);
    initial["players"]["P1"]["zones"]["deck"] =
        json!([{"id":"drawn","card":"subject-draw"},{"id":"spare","card":"subject-draw"}]);
    initial["players"]["P2"]["zones"]["field"] = json!([]);
    initial["players"]["P2"]["zones"]["hand"] = json!([]);
    initial
}

fn pending(game: &mut Game, card: &str, count: usize) -> CardPlay {
    finish_checks(game);
    let question = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &question.domain else {
        panic!("printed trigger order")
    };
    assert_eq!(
        options.len(),
        count,
        "each committed discard supplies one occurrence"
    );
    let option = options.iter().find(|option| option.card == card).unwrap();
    game.answer_internal_card(
        question.actor,
        question.token,
        Answer::Pending(option.handle),
    )
    .unwrap()
}

fn pay(game: &mut Game, play: CardPlay) -> CardPlay {
    if let CardPlay::Awaiting(question) = play {
        assert_eq!(
            question.domain,
            InputDomain::OptionalCost,
            "only the resolution payment can intervene"
        );
        game.answer_internal_card(question.actor, question.token, Answer::OptionalCost(true))
            .unwrap()
    } else {
        play
    }
}

#[test]
fn real_hand_activation_costs_publish_both_dragoon_occurrences_after_the_outer_body() {
    let mut initial_state = initial("BP15-060", false);
    initial_state["players"]["P1"]["zones"]["hand"] = json!([
        {"id":"payer","card":"BP15-074"},{"id":"material","card":"BP01-080"}
    ]);
    initial_state["players"]["P1"]["zones"]["deck"] = json!([
        {"id":"d0","card":"subject-draw"},{"id":"d1","card":"subject-draw"},
        {"id":"d2","card":"subject-draw"},{"id":"d3","card":"subject-draw"}
    ]);
    let mut game = prepared_program(&initial_state, &discard_all());
    let ability = selection().current["BP15-074"]
        .program
        .card()
        .abilities
        .iter()
        .find(|ability| {
            ability.node.kind == AbilityKind::Activated
                && ability.node.active_zones == [ZoneKind::Hand]
        })
        .unwrap()
        .node
        .id;
    let mut outer_play = game
        .activate_internal_card("payer", ability, PlayerId { seat: 1 })
        .unwrap();
    while let CardPlay::Awaiting(question) = outer_play {
        let (InputDomain::CostMaterials(domain) | InputDomain::Targets(domain)) = &question.domain
        else {
            panic!("the real hand activation only selects its second discard material");
        };
        assert_eq!(domain.members.len(), 1);
        assert_eq!(domain.members[0].card.as_deref(), Some("BP01-080"));
        let answer = if matches!(&question.domain, InputDomain::CostMaterials(_)) {
            Answer::CostMaterials(vec![domain.members[0].handle])
        } else {
            Answer::Targets(vec![domain.members[0].handle])
        };
        outer_play = game
            .answer_internal_card(question.actor, question.token, answer)
            .unwrap();
    }
    let activation = resolved(outer_play);
    assert_eq!(
        activation
            .progress
            .facts
            .iter()
            .filter(|fact| matches!(fact, Fact::Discard(_)))
            .count(),
        2
    );
    assert_eq!(
        game.projection(View::Referee).unwrap()["P1"]["hand"],
        json!(["d0", "d1"])
    );
    for remaining in [2_usize, 1_usize] {
        let play = pending(&mut game, "BP15-060", remaining);
        let play = pay(&mut game, play);
        if !matches!(play, CardPlay::Cancelled) {
            resolved(play);
        }
    }
    finish_checks(&mut game);
    let projection = game.projection(View::Referee).unwrap();
    assert_eq!(projection["P1"]["hand"], json!(["d0", "d1", "d2"]));
    assert_eq!(projection["P1"]["deck"], json!(["d3"]));
    assert_eq!(projection["P1"]["cemetery"], json!(["payer", "material"]));
    assert_eq!(projection["objects"]["source"]["acted"], true);
    assert_eq!(projection["P1"]["pp"]["current"], 9_u8);
}
