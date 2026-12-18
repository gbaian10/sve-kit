use super::*;

fn checks(board: &mut Game) {
    while board.internal_card_stage() == Some(ResumeStage::CheckTiming) {
        board.resume_internal_card().unwrap();
    }
}

fn finish(board: &mut Game, mut play: CardPlay) -> usize {
    let mut targets = 0_usize;
    while let CardPlay::Awaiting(q) = play {
        let answer = match &q.domain {
            InputDomain::Targets(domain) => {
                targets = targets.checked_add(1).unwrap();
                assert_eq!(
                    domain.members.len(),
                    1,
                    "this is implicit, not a second formal target"
                );
                Answer::Targets(vec![domain.members[0].handle])
            }
            InputDomain::WardEntry { .. } => Answer::WardEntry(false),
            other => panic!("unexpected printed decision {other:?}"),
        };
        play = board
            .answer_internal_card(q.actor, q.token, answer)
            .unwrap();
    }
    checks(board);
    targets
}

fn settle(board: &mut Game) -> usize {
    let mut targets = 0_usize;
    loop {
        checks(board);
        let Some(q) = board.internal_pending_choice().unwrap() else {
            return targets;
        };
        let InputDomain::Pending(options) = &q.domain else {
            panic!("printed pending ability");
        };
        let play = board
            .answer_internal_card(q.actor, q.token, Answer::Pending(options[0].handle))
            .unwrap();
        targets = targets.checked_add(finish(board, play)).unwrap();
    }
}

fn position() -> Value {
    let mut initial = draw_position();
    initial["turn"]["elapsed_turns"] = json!({"P1":7_u8,"P2":6_u8});
    initial["players"]["P1"]["zones"]["field"] = json!([]);
    initial["players"]["P2"]["zones"]["field"] = json!([]);
    initial["players"]["P2"]["zones"]["hand"] = json!([]);
    initial["players"]["P1"]["zones"]["deck"] = json!([{"id":"draw","card":"BP01-171"}]);
    initial
}

fn board(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "target-self-current",
    )
    .unwrap()
}

#[test]
fn disciple_all_printings_choose_only_when_awakened_and_draw_only_after_self_damage() {
    for number in ["BP05-063", "BP05-P29"] {
        for maximum in [6_u8, 7_u8] {
            for other in [None, Some("P1"), Some("P2")] {
                let mut initial = position();
                initial["players"]["P1"]["pp"] = json!({"current":maximum,"max":maximum});
                initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":number}]);
                if let Some(player) = other {
                    initial["players"][player]["zones"]["field"] = json!([{"id":"victim","card":"BP01-171","state":{"hp":20_u8,"max_hp":20_u8}}]);
                }
                let mut game = board(&initial);
                let play = game
                    .play_internal_card("source", PlayerId { seat: 1 })
                    .unwrap();
                let declarations = finish(&mut game, play)
                    .checked_add(settle(&mut game))
                    .unwrap();
                assert_eq!(
                    declarations,
                    usize::from(maximum == 7 && other.is_some()),
                    "Awakened enables the choice; Q724 cancels without a legal target"
                );
                let hit = maximum == 7 && other.is_some();
                let state = game.projection(View::Referee).unwrap();
                assert_eq!(
                    state["objects"]["source"]["hp"],
                    if hit { 2_u8 } else { 3_u8 }
                );
                assert_eq!(
                    state["P1"]["hand"].as_array().unwrap().len(),
                    usize::from(hit),
                    "only the own-turn ability damage draws one card"
                );
                if other.is_some() {
                    assert_eq!(
                        state["objects"]["victim"]["hp"],
                        if hit { 19_u8 } else { 20_u8 }
                    );
                }
            }
        }
    }
}

#[test]
fn karen_both_printings_die_after_the_shared_damage_and_do_nothing_without_a_target() {
    for (base, form) in [("CP02-026", "CP02-027"), ("CP02-P20", "CP02-P21")] {
        for has_target in [false, true] {
            let mut initial = position();
            initial["players"]["P1"]["zones"]["field"] = json!([{"id":"source","card":base}]);
            initial["players"]["P1"]["zones"]["hand"] = json!([]);
            initial["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"form","card":form}]);
            if has_target {
                initial["players"]["P2"]["zones"]["field"] =
                    json!([{"id":"victim","card":"BP01-171","state":{"hp":20_u8,"max_hp":20_u8}}]);
            }
            let mut game = board(&initial);
            assert_eq!(
                game.internal_rule_action(
                    &json!({"do":"evolve","source":"source","evolve_card":"form","pay":{"pp":1_u8}})
                )
                .unwrap()
                .outcome,
                "resolved"
            );
            assert_eq!(settle(&mut game), usize::from(has_target));
            let state = game.projection(View::Referee).unwrap();
            assert_eq!(
                state["P1"]["field"].as_array().unwrap().len(),
                usize::from(!has_target),
                "Q927: no legal target means no damage to Karen"
            );
            if has_target {
                assert_eq!(
                    state["objects"]["victim"]["hp"], 17_u8,
                    "the opponent takes all three damage even though Karen dies in the same instruction"
                );
            } else {
                assert_eq!(state["objects"]["source"]["hp"], 2_u8);
            }
        }
    }
}
