use super::*;

#[test]
fn belphomet_creates_a_tentacle_only_if_mechagod_reaches_the_cemetery() {
    for replaced in [false, true] {
        let mut initial = position_with_source("BP17-040", "hand");
        initial["players"]["P1"]["zones"]["field"] = json!([{"id":"mechagod","card":"BP07-103"}]);
        if replaced {
            initial["players"]["P2"]["zones"]["field"] = json!([{"id":"fafnir","card":"BP18-061"}]);
        }
        let mut game = game(&initial);
        resolved(enter_with_fanfare(&mut game, "BP17-040"));
        finish_checks(&mut game);

        let state = game.projection(View::Referee).unwrap();
        assert_eq!(game.internal_card_stage(), None);
        assert_eq!(state["turn"]["phase"], "main");
        if replaced {
            assert_eq!(state["P1"]["banish"], json!(["mechagod"]));
            assert_eq!(state["P1"]["cemetery"], json!([]));
            assert_eq!(state["P1"]["field"], json!(["source"]));
            assert_eq!(state["P2"]["field"], json!(["fafnir"]));
        } else {
            assert_eq!(state["P1"]["banish"], json!([]));
            assert_eq!(state["P1"]["cemetery"], json!(["mechagod"]));
            let field = state["P1"]["field"].as_array().unwrap();
            assert_eq!(field.len(), 2);
            assert_eq!(field[0], "source");
            let tentacle = &state["objects"][field[1].as_str().unwrap()];
            assert!(tentacle["name"].as_str() == Some("蹂躙の触手"));
        }
    }
}

#[test]
fn hydro_hurricane_deals_damage_only_for_followers_actually_destroyed() {
    for replaced in [false, true] {
        let mut initial = position_with_source("CP03-007", "hand");
        initial["players"]["P2"]["zones"]["field"] = json!([
            {"id":"first","card":"BP01-037"}, {"id":"second","card":"BP01-037"}
        ]);
        if replaced {
            initial["players"]["P1"]["zones"]["field"] = json!([{"id":"fafnir","card":"BP18-061"}]);
        }
        let mut game = game(&initial);
        let play = enter_with_fanfare(&mut game, "CP03-007");
        let choice = await_card_choice(play);
        let InputDomain::Targets(domain) = &choice.domain else {
            panic!("the fanfare chooses opposing followers");
        };
        assert_eq!(domain.members.len(), 2);
        resolved(
            game.answer_internal_card(
                choice.actor,
                choice.token,
                Answer::Targets(domain.members.iter().map(|member| member.handle).collect()),
            )
            .unwrap(),
        );
        finish_checks(&mut game);

        let state = game.projection(View::Referee).unwrap();
        assert_eq!(game.internal_card_stage(), None);
        assert_eq!(state["turn"]["phase"], "main");
        assert_eq!(state["P2"]["field"], json!([]));
        let (destination, life) = if replaced {
            ("banish", 20_u8)
        } else {
            ("cemetery", 18_u8)
        };
        assert_eq!(state["P2"][destination], json!(["first", "second"]));
        assert_eq!(state["P2"]["leader"]["life"], life);
    }
}
