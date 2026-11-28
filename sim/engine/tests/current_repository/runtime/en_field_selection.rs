use super::event_cemetery::finish_checks;
use super::union_burst_batch1::{finish, pending, question};
use super::*;

fn game(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "en-field-selection",
    )
    .unwrap()
}

fn pick(game: &mut Game, question: &DecisionView, card: &str) -> CardPlay {
    let InputDomain::Targets(domain) = &question.domain else {
        panic!("field selection");
    };
    let handle = domain
        .members
        .iter()
        .find(|member| member.card.as_deref() == Some(card))
        .unwrap()
        .handle;
    game.answer_internal_card(question.actor, question.token, Answer::Targets(vec![handle]))
        .unwrap()
}

#[test]
fn laina_q771_buries_an_aura_follower_and_uses_its_current_damaged_defense() {
    let mut initial = draw_position();
    initial["players"]["P1"]["leader"]["life"] = json!(10_u8);
    initial["players"]["P1"]["zones"]["hand"] =
        json!([{"id":"source","card":"GFB01d-001EN"}]);
    initial["players"]["P2"]["zones"]["field"] = json!([{
        "id":"aegis", "card":"BP02-089", "state":{"hp":7_u8,"max_hp":10_u8,"damage":3_u8}
    }]);
    let mut game = game(&initial);
    let play = game
        .play_internal_card("source", PlayerId { seat: 1 })
        .unwrap();
    assert!(matches!(finish(&mut game, play), CardPlay::Entered(_)));
    let burial = question(pending(&mut game, "GFB01d-001EN"));
    assert_eq!(burial.actor, PlayerId { seat: 2 });
    assert!(matches!(pick(&mut game, &burial, "BP02-089"), CardPlay::Resolved(_)));
    let view = game.projection(View::Referee).unwrap();
    assert_eq!(view["P2"]["cemetery"], json!(["aegis"]));
    assert_eq!(view["P1"]["leader"]["life"], 17_u8);
}

#[test]
fn laina_gains_no_defense_without_a_follower_to_bury() {
    let mut initial = draw_position();
    initial["players"]["P1"]["leader"]["life"] = json!(10_u8);
    initial["players"]["P1"]["zones"]["hand"] =
        json!([{"id":"source","card":"GFB01d-001EN"}]);
    let mut game = game(&initial);
    let play = game
        .play_internal_card("source", PlayerId { seat: 1 })
        .unwrap();
    finish(&mut game, play);
    let resolution = pending(&mut game, "GFB01d-001EN");
    resolved(finish(&mut game, resolution));
    assert_eq!(
        game.projection(View::Referee).unwrap()["P1"]["leader"]["life"],
        10_u8
    );
}

#[test]
fn date_masamune_q1381_leaves_the_second_choice_to_the_first_targets_controller() {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["field"] = json!([
        {"id":"date","card":"GFD02-020EN"},
        {"id":"diamond","card":"BP03-091"},
        {"id":"second","card":"BP01-037"}
    ]);
    initial["players"]["P1"]["zones"]["evolve_deck"] =
        json!([{"id":"form","card":"GFD02-021EN"}]);
    initial["players"]["P2"]["zones"]["field"] = json!([
        {"id":"first","card":"BP19-057"},
        {"id":"own-aura","card":"BP02-089"},
        {"id":"own-ordinary","card":"BP01-040"}
    ]);
    let mut game = game(&initial);
    assert_eq!(
        game.internal_rule_action(
            &json!({"do":"evolve","source":"date","evolve_card":"form","pay":{"pp":4_u8}})
        )
        .unwrap()
        .outcome,
        "resolved"
    );
    let first = question(pending(&mut game, "GFD02-021EN"));
    assert_eq!(first.actor, PlayerId { seat: 1 });
    let second = question(pick(&mut game, &first, "BP19-057"));
    assert_eq!(second.actor, PlayerId { seat: 2 });
    let InputDomain::Targets(domain) = &second.domain else {
        panic!("second destruction must choose a follower");
    };
    let mut candidates = domain
        .members
        .iter()
        .filter_map(|member| member.card.as_deref())
        .collect::<Vec<_>>();
    candidates.sort_unstable();
    assert_eq!(candidates, ["BP01-037", "BP01-040", "BP03-091", "BP19-057"]);
    resolved(pick(&mut game, &second, "BP01-037"));
    finish_checks(&mut game);
    let view = game.projection(View::Referee).unwrap();
    assert!(view["P2"]["field"].as_array().unwrap().contains(&json!("first")));
    assert_eq!(view["P1"]["cemetery"], json!(["second"]));
    assert_eq!(view["P1"]["field"], json!(["date", "diamond"]));
}
