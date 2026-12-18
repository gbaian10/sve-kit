use super::*;

fn end(game: &mut Game) {
    game.internal_rule_action(&json!({"do":"end-phase"}))
        .unwrap();
}

#[test]
fn bp14_p30_all_printings_pay_with_the_amulet_then_the_commander_keeps_its_granted_attack() {
    for printing in ["BP14-P30", "BP14-T03"] {
        let mut initial = grant_position("BP01-037");
        initial["players"]["P1"]["zones"]["hand"] = json!([]);
        initial["players"]["P1"]["zones"]["field"] =
            json!([{"id":"source","card":printing},{"id":"commander","card":"BP01-036"}]);
        let mut game = game(&initial);
        let activation = game
            .activate_internal_card("source", activated(printing), actor())
            .unwrap();
        finish_grant_play(&mut game, activation, Some("BP01-036"));
        finish_checks(&mut game);
        let view = game.projection(View::Referee).unwrap();
        for zone in ["field", "cemetery"] {
            assert!(
                !view["P1"][zone]
                    .as_array()
                    .unwrap()
                    .contains(&json!("source")),
                "the token leaves the field as payment and is erased from the cemetery"
            );
        }
        assert_eq!(view["P1"]["pp"]["current"], 9_u8);
        game.internal_rule_action(
            &json!({"do":"attack","attacker":"commander","target":"P2.leader"}),
        )
        .unwrap();
        resolve_grant_trigger(&mut game, 2, None);
        assert_eq!(
            game.projection(View::Referee).unwrap()["P2"]["leader"]["life"],
            18_u8
        );
    }
}

#[test]
fn bp17_p33_all_printings_hurt_the_owner_only_before_awakening_at_its_actual_end() {
    for printing in ["BP17-P33", "BP17-T06"] {
        for awakened in [false, true] {
            let mut initial = grant_position("BP01-037");
            initial["players"]["P1"]["zones"]["hand"] = json!([]);
            initial["players"]["P1"]["zones"]["ex"] = json!([{"id":"curse","card":printing}]);
            initial["players"]["P1"]["pp"]["max"] = json!(if awakened { 7_u8 } else { 6_u8 });
            initial["players"]["P1"]["pp"]["current"] = json!(if awakened { 7_u8 } else { 6_u8 });
            let mut game = game(&initial);
            end(&mut game);
            resolve_grant_trigger(&mut game, 1, None);
            assert_eq!(
                game.projection(View::Referee).unwrap()["P1"]["leader"]["life"],
                if awakened { 20_u8 } else { 19_u8 }
            );
        }
    }
}

#[test]
fn cp04_045_all_printings_return_the_real_priconne_spell_then_its_granted_ex_trigger_cleans_up() {
    for printing in ["CP04-045", "CP04-P33", "PCS01-018"] {
        let mut initial = grant_position(printing);
        initial["players"]["P1"]["zones"]["cemetery"] =
            json!([{"id":"recovered","card":"CP04-118"}]);
        let mut game = rules_game(&initial);
        play_grant_source(&mut game, None);
        resolve_grant_trigger(&mut game, 2, Some("CP04-118"));
        assert!(
            game.projection(View::Referee).unwrap()["P1"]["ex"]
                .as_array()
                .unwrap()
                .contains(&json!("recovered"))
        );
        end(&mut game);
        resolve_grant_trigger(&mut game, 2, None);
        assert!(
            game.projection(View::Referee).unwrap()["P1"]["cemetery"]
                .as_array()
                .unwrap()
                .contains(&json!("recovered"))
        );
    }
}

#[test]
fn bp17_079_all_printings_discard_two_machine_cards_then_replay_the_same_ex_card_for_one_pp() {
    for printing in ["BP17-079", "BP17-P18"] {
        let mut initial = grant_position("BP01-037");
        initial["players"]["P1"]["zones"]["hand"] =
            json!([{"id":"first","card":"BP07-079"},{"id":"second","card":"BP07-079"}]);
        initial["players"]["P1"]["zones"]["field"] = json!([{"id":"source","card":printing}]);
        let mut game = with_producer(
            &initial,
            Action::Destroy {
                objects: own_followers(),
            },
        );
        run_grant_producer(&mut game);
        resolve_grant_trigger(&mut game, 3, None);
        let returned = game.projection(View::Referee).unwrap();
        assert_eq!(returned["P1"]["ex"], json!(["source"]));
        assert_eq!(returned["P1"]["hand"], json!([]));
        assert!(
            returned["P1"]["cemetery"]
                .as_array()
                .unwrap()
                .contains(&json!("first"))
        );
        assert!(
            returned["P1"]["cemetery"]
                .as_array()
                .unwrap()
                .contains(&json!("second"))
        );
        play_grant_source(&mut game, None);
        resolve_grant_trigger(&mut game, 2, None);
        let replayed = game.projection(View::Referee).unwrap();
        assert_eq!(
            replayed["P1"]["pp"]["current"], 9_u8,
            "the real payment applies the granted -1 once"
        );
        assert!(
            has_granted_keyword(&replayed, "source", "指定攻撃"),
            "the complete Fanfare distinguishes EX entry from hand entry"
        );
    }
}

#[test]
fn bp18_080_and_081_all_printings_pay_the_real_discard_create_a_bat_then_super_evolve_its_field_aura()
 {
    for (base, form) in [
        ("BP18-080", "BP18-081"),
        ("BP18-SL20", "BP18-SL21"),
        ("PR-479", "PR-480"),
    ] {
        let mut initial = grant_position(base);
        initial["turn"]["elapsed_turns"] = json!({"P1":7_u8,"P2":6_u8});
        initial["players"]["P1"]["sep"] = json!(1_u8);
        initial["players"]["P1"]["zones"]["hand"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"discard","card":"BP02-069"}));
        initial["players"]["P1"]["zones"]["field"] = json!([{"id":"bat","card":"BP01-T15"}]);
        initial["players"]["P1"]["zones"]["deck"] = json!([{"id":"drawn","card":"BP01-037"}]);
        initial["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"form","card":form}]);
        let mut game = game(&initial);
        play_grant_source(&mut game, None);
        resolve_grant_trigger(&mut game, 2, None);
        let created = game.projection(View::Referee).unwrap();
        assert_eq!(created["P1"]["hand"], json!(["drawn"]));
        assert!(
            created["P1"]["cemetery"]
                .as_array()
                .unwrap()
                .contains(&json!("discard"))
        );
        assert_eq!(created["P1"]["ex"].as_array().unwrap().len(), 1);
        assert!(!has_granted_keyword(&created, "bat", "疾走"));
        game.internal_rule_action(&json!({"do":"evolve","source":"source","evolve_card":"form","pay":{"pp":1_u8,"sep":1_u8}})).unwrap();
        resolve_grant_trigger(&mut game, 1, Some("BP01-037"));
        resolve_grant_trigger(&mut game, 2, None);
        let evolved = game.projection(View::Referee).unwrap();
        assert_eq!(evolved["objects"]["enemy"]["hp"], 3_u8);
        assert!(has_granted_keyword(&evolved, "bat", "疾走"));
        assert!(has_granted_keyword(&evolved, "bat", "必殺"));
        let ex = evolved["P1"]["ex"][0].as_str().unwrap();
        assert!(
            !has_granted_keyword(&evolved, ex, "疾走"),
            "the granted field aura does not grant keywords to EX cards"
        );
    }
}

#[test]
fn bp17_p33_all_printings_require_awakening_and_the_complete_spell_increases_its_chosen_rowens_damage()
 {
    for printing in ["BP17-P33", "BP17-T06"] {
        for awakened in [false, true] {
            let mut initial = grant_position("BP01-037");
            initial["players"]["P1"]["zones"]["hand"] = json!([]);
            initial["players"]["P1"]["zones"]["ex"] = json!([{"id":"source","card":printing}]);
            initial["players"]["P1"]["zones"]["field"] = json!([{"id":"rowen","card":"BP17-055"}]);
            initial["players"]["P1"]["pp"]["max"] = json!(if awakened { 7_u8 } else { 6_u8 });
            initial["players"]["P1"]["pp"]["current"] = json!(if awakened { 7_u8 } else { 6_u8 });
            let mut game = game(&initial);
            if !awakened {
                let before = format!("{game:?}");
                game.play_internal_card("source", actor()).unwrap_err();
                assert_eq!(
                    format!("{game:?}"),
                    before,
                    "failed printed restriction does not consume the token"
                );
                continue;
            }
            play_grant_source(&mut game, Some("BP17-055"));
            game.internal_rule_action(&json!({"do":"attack","attacker":"rowen","target":"enemy"}))
                .unwrap();
            resolve_grant_trigger(&mut game, 2, Some("BP01-037"));
            let after = game.projection(View::Referee).unwrap();
            assert_eq!(
                after["objects"]["enemy"]["hp"], 2_u8,
                "the printed 2 damage becomes 3"
            );
            assert_eq!(
                after["P2"]["leader"]["life"], 18_u8,
                "the awakened printed 1 damage becomes 2"
            );
        }
    }
}
