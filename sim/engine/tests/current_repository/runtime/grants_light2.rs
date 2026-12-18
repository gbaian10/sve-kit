use super::*;

fn pass_quick(game: &mut Game) {
    for _ in 0_u8..4 {
        finish_checks(game);
        if game.internal_pending_choice().unwrap().is_some() {
            return;
        }
        let Some(question) = game.internal_quick_choice().unwrap() else {
            return;
        };
        game.answer_internal_card(question.actor, question.token, Answer::Quick(None))
            .unwrap();
    }
    panic!("Quick window did not close");
}

#[test]
fn bp06_018_all_printings_count_only_face_up_evolve_followers_and_stand_on_the_granted_attack() {
    for printing in ["BP06-018", "BP06-SL04", "PR-212"] {
        for count in [2_u8, 3, 7] {
            let mut initial = grant_position(printing);
            initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"BP01-037","state":{"acted":true}},{"id":"other","card":"BP01-037","state":{"acted":true}}]);
            let mut cards = (0..count)
                .map(|n| json!({"id":format!("used-{n}"),"card":"BP02-119","face_up":true}))
                .collect::<Vec<_>>();
            cards.push(json!({"id":"down","card":"BP02-119","face_up":false}));
            cards.push(json!({"id":"ordinary","card":"BP01-037","face_up":true}));
            initial["players"]["P1"]["zones"]["evolve_deck"] = json!(cards);
            let mut game = rules_game(&initial);
            let before = game.projection(View::Referee).unwrap();
            play_grant_source(&mut game, None);
            resolve_grant_trigger(&mut game, 2, None);
            let buffed = game.projection(View::Referee).unwrap();
            assert_eq!(
                buffed["objects"]["source"]["power"]
                    .as_i64()
                    .unwrap()
                    .checked_sub(before["objects"]["source"]["power"].as_i64().unwrap())
                    .unwrap(),
                i64::from(count)
            );
            assert_eq!(
                has_granted_keyword(&buffed, "source", "指定攻撃"),
                count >= 3
            );
            game.internal_rule_action(&json!({"do":"attack","attacker":"source","target":"enemy"}))
                .unwrap();
            if count == 7 {
                resolve_grant_trigger(&mut game, 2, None);
                assert_eq!(
                    game.projection(View::Referee).unwrap()["objects"]["source"]["acted"],
                    false
                );
                pass_quick(&mut game);
                game.internal_rule_action(
                    &json!({"do":"attack","attacker":"source","target":"other"}),
                )
                .unwrap();
                assert!(
                    game.internal_pending_choice().unwrap().is_none(),
                    "the same granted attack cannot stand it twice in one turn"
                );
            } else {
                assert!(game.internal_pending_choice().unwrap().is_none());
            }
        }
    }
}

#[test]
fn bp18_017_buffs_the_other_follower_and_grants_rush_with_a_turn_shield() {
    let mut initial = grant_position("BP18-017");
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"ally","card":"BP01-037"}]);
    let mut game = with_producer(&initial, damage_own());
    play_grant_source(&mut game, None);
    resolve_grant_trigger(&mut game, 1, Some("BP01-037"));
    let before = game.projection(View::Referee).unwrap();
    assert_eq!(before["objects"]["ally"]["power"], 6_u8);
    assert!(has_granted_keyword(&before, "ally", "突進"));
    assert!(!has_granted_keyword(&before, "source", "突進"));
    run_grant_producer(&mut game);
    assert_eq!(
        game.projection(View::Referee).unwrap()["objects"]["ally"]["hp"],
        before["objects"]["ally"]["hp"]
    );
}

#[test]
fn both_uzuki_cards_and_all_printings_search_without_their_own_name_then_pay_lesson_once_to_discount_the_actual_ex_play()
 {
    for printing in ["ECP02-015", "ECP02-SL09", "ECP02-SP04", "ECP02-U04"] {
        for cute in [4_u8, 5] {
            let mut initial = grant_position(printing);
            initial["players"]["P1"]["zones"]["deck"] = json!([{"id":"same","card":printing},{"id":"discounted","card":"ECP02-013"},{"id":"other","card":"ECP02-008"}]);
            initial["players"]["P1"]["zones"]["ex"] =
                json!([{"id":"item1","card":"PR-155"},{"id":"item2","card":"PR-156"}]);
            initial["players"]["P1"]["zones"]["cemetery"] = json!(
                (0..cute)
                    .map(|n| json!({"id":format!("cute-{n}"),"card":"CP02-008"}))
                    .collect::<Vec<_>>()
            );
            let mut game = rules_game(&initial);
            play_grant_source(&mut game, None);
            resolve_grant_trigger(&mut game, 1, None);
            let searched = game.projection(View::Referee).unwrap();
            assert!(
                searched["P1"]["deck"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("same")),
                "same-name exclusion uses the actual source printing"
            );
            assert!(
                searched["P1"]["ex"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("discounted"))
            );
            assert_eq!(
                searched["P1"]["ex"].as_array().unwrap().len(),
                if cute == 5 { 4 } else { 3 }
            );
            let step = game
                .activate_internal_card("source", activated(printing), actor())
                .unwrap();
            finish_grant_play(&mut game, step, Some("ECP02-013"));
            finish_checks(&mut game);
            let paid = game.projection(View::Referee).unwrap();
            assert_eq!(
                paid["P1"]["ex"].as_array().unwrap().len(),
                searched["P1"]["ex"]
                    .as_array()
                    .unwrap()
                    .len()
                    .checked_sub(1)
                    .unwrap()
            );
            let before_retry = format!("{game:?}");
            game.activate_internal_card("source", activated(printing), actor()).expect_err(
                "a second material and target remain, but the printed once-per-turn limit is used"
            );
            assert_eq!(format!("{game:?}"), before_retry);
            let play_step = game.play_internal_card("discounted", actor()).unwrap();
            finish_grant_play(&mut game, play_step, None);
            let played = game.projection(View::Referee).unwrap();
            assert!(
                played["P1"]["field"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("discounted"))
            );
            assert_eq!(
                played["P1"]["pp"]["current"], paid["P1"]["pp"]["current"],
                "the granted -5 reaches the real payment and floors the two-PP card at zero"
            );
        }
    }
}
