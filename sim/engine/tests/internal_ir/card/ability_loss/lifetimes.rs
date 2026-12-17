use super::*;

fn timed(until: &str) -> Value {
    let mut tree = input();
    tree["cards"]["unit-follower"]["abilities"][1]["activate"]["do"][0]["apply"]["until"] =
        json!(until);
    tree
}

fn decks() -> Value {
    let mut zones = json!({});
    for player in ["P1", "P2"] {
        zones[player]["deck"] = json!(
            (0_u8..6)
                .map(|n| json!({"id":format!("{player}-draw{n}"),"card":"unit-follower"}))
                .collect::<Vec<_>>()
        );
    }
    zones
}

fn end_phase(game: &mut Game) {
    game.internal_rule_action(&json!({"do":"end-phase"}))
        .unwrap();
    if game.projection(View::Referee).unwrap()["flow"]["stage"] == "guard" {
        game.internal_rule_action(&json!({"do":"guard-act","select":[]}))
            .unwrap();
    }
}

fn end_turn(game: &mut Game) {
    end_phase(game);
    quick::pass(game);
}

#[test]
fn self_loss_keeps_the_current_resolution_and_later_grants_until_its_selected_turn_end() {
    for until in ["turn", "next_opp_turn", "game"] {
        let mut tree = timed(until);
        tree["cards"]["unit-follower"]["abilities"][1]["activate"]["do"] = json!([
            {"apply":{"on":"this","effect":{"lose_abilities":{}},"until":until}},
            {"grant":{"on":"this","keywords":["storm"]}},
            {"life":{"who":"self","delta":1}}
        ]);
        let (mut game, card) = boxed::board_in_zones(&tree, false, &decks());
        boxed::activate(&mut game, &card, 2);
        let view = game.projection(View::Referee).unwrap();
        assert_eq!(
            view["P1"]["leader"]["life"], 21,
            "self loss does not cancel this resolution"
        );
        assert_eq!(view["objects"]["s"]["keywords"], json!(["storm"]));
        let ability = card
            .card()
            .abilities
            .iter()
            .find(|a| a.source.line == 2)
            .unwrap()
            .node
            .id;
        game.activate_internal_card("s", ability, PlayerId { seat: 1 })
            .unwrap_err();
        end_turn(&mut game);
        assert_eq!(
            game.projection(View::Referee).unwrap()["objects"]["s"]["keywords"],
            if until == "turn" {
                json!(["guard", "storm"])
            } else {
                json!(["storm"])
            }
        );
        end_turn(&mut game);
        assert_eq!(
            game.projection(View::Referee).unwrap()["objects"]["s"]["keywords"],
            if until == "game" {
                json!(["storm"])
            } else {
                json!(["guard", "storm"])
            }
        );
    }
}
