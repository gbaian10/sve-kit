use super::*;

#[test]
fn every_player_draw_header_counts_each_successful_draw_including_turn_start() {
    let program = boxed::program(&evolution_linked_movement::tree(&[
        (
            "auto",
            json!({"on":{"drew":{"who":"all"}},"do":[{"buff":{"on":"this","power":1}}]}),
        ),
        (
            "activate",
            json!({"cost":{"pp":0},"do":[{"each_player":{"as":"p","stages":[[
                {"draw":{"who":"p","n":2}}
            ]]}}]}),
        ),
    ]));
    let mut initial = setup(1, json!([]));
    for (seat, observer) in [("P1", "observer-one"), ("P2", "observer-two")] {
        initial["players"][seat]["zones"]["hand"] = json!([]);
        initial["players"][seat]["zones"]["field"] =
            json!([{"id":observer,"card":"unit-follower"}]);
        initial["players"][seat]["zones"]["deck"] = json!(
            (0_u8..4)
                .map(|index| json!({"id":format!("{seat}-draw-{index}"),"card":"unit-spell"}))
                .collect::<Vec<_>>()
        );
    }
    let mut game = evolution_linked_movement::loaded(&initial, &program);
    game.load_internal_card("unit-spell", &card(vec![]))
        .unwrap();
    let ability = program.card().abilities[1].node.id;
    resolved(
        game.activate_internal_card("observer-one", ability, PlayerId { seat: 1 })
            .unwrap(),
    );
    let actors = resolve_draw_observers(&mut game, 8);
    assert_eq!(
        actors.iter().filter(|&&seat| seat == 1).count(),
        4,
        "the first observer sees all four draws"
    );
    assert_eq!(
        actors.iter().filter(|&&seat| seat == 2).count(),
        4,
        "the second observer sees all four draws"
    );
    let after_effect = game.projection(View::Referee).unwrap();
    for observer in ["observer-one", "observer-two"] {
        assert_eq!(
            after_effect["objects"][observer]["power"], 6,
            "each observer resolves once for every drawn card"
        );
    }

    boxed::end_turn(&mut game);
    let actors = resolve_draw_observers(&mut game, 2);
    assert_eq!(
        actors,
        [2, 1],
        "turn-player order applies to both observers of the start draw"
    );
    let after_start = game.projection(View::Referee).unwrap();
    assert_eq!(
        after_start["P2"]["hand"].as_array().unwrap().len(),
        3,
        "the rule draws one more card"
    );
    for observer in ["observer-one", "observer-two"] {
        assert_eq!(
            after_start["objects"][observer]["power"], 7,
            "the start draw also produces one occurrence per observer"
        );
    }
    assert!(
        game.internal_pending_choice().unwrap().is_none(),
        "there are no duplicate draw occurrences"
    );
}

fn resolve_draw_observers(game: &mut Game, count: usize) -> Vec<u32> {
    use sve_engine::game::internal::InputDomain;
    let mut actors = Vec::new();
    for _ in 0..count {
        while game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
            game.resume_internal_card().unwrap();
        }
        let pending = game.internal_pending_choice().unwrap().unwrap();
        let InputDomain::Pending(options) = &pending.domain else {
            panic!("a committed draw queues a printed observer");
        };
        actors.push(pending.actor.seat);
        resolved(
            game.answer_internal_card(
                pending.actor,
                pending.token,
                Answer::Pending(options[0].handle),
            )
            .unwrap(),
        );
    }
    while game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
        game.resume_internal_card().unwrap();
    }
    actors
}
