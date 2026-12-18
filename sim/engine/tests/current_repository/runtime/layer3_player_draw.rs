use super::event_cemetery::finish_checks;
use super::union_burst_batch1::{pending, question};
use super::*;

fn initial() -> Value {
    let mut value = draw_position();
    value["players"]["P1"]["leader"]["class"] = json!("ナイトメア");
    value["players"]["P2"]["leader"]["class"] = json!("ウィッチ");
    value["players"]["P1"]["zones"]["hand"] = json!([]);
    value["players"]["P1"]["zones"]["field"] = json!([{"id":"ruzen","card":"BP10-076"}]);
    value
}

fn loaded(value: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        value,
        &Value::Null,
        &Value::Null,
        "ruzen",
    )
    .unwrap()
}

#[test]
fn ruzen_blocks_craigs_draw_but_not_his_discard_or_the_play_of_insight_even_on_an_empty_deck() {
    for empty in [false, true] {
        let mut value = initial();
        value["turn"]["active"] = json!("P2");
        value["players"]["P2"]["zones"]["hand"] = json!([
            {"id":"craig","card":"BP02-046"},{"id":"insight","card":"SD03-005"},{"id":"fee","card":"BP01-037"}
        ]);
        value["players"]["P2"]["zones"]["deck"] = if empty {
            json!([])
        } else {
            json!([{"id":"d","card":"BP01-037"}])
        };
        let mut board = loaded(&value);
        assert!(matches!(
            board
                .play_internal_card("craig", PlayerId { seat: 2 })
                .unwrap(),
            CardPlay::Entered(_)
        ));
        let q = question(pending(&mut board, "BP02-046"));
        assert_eq!(q.actor, PlayerId { seat: 2 });
        let InputDomain::Targets(domain) = &q.domain else {
            panic!("Craig still discards")
        };
        let fee = domain
            .members
            .iter()
            .find(|member| member.card.as_deref() == Some("BP01-037"))
            .unwrap()
            .handle;
        resolved(
            board
                .answer_internal_card(q.actor, q.token, Answer::Targets(vec![fee]))
                .unwrap(),
        );
        finish_checks(&mut board);
        resolved(
            board
                .play_internal_card("insight", PlayerId { seat: 2 })
                .unwrap(),
        );
        finish_checks(&mut board);
        let after = board.projection(View::Referee).unwrap();
        assert_eq!(after["P2"]["hand"], json!([]));
        assert_eq!(
            after["P2"]["deck"].as_array().unwrap().len(),
            usize::from(!empty)
        );
        assert!(after["game"]["winner"].is_null());
    }
}

#[test]
fn ruzens_damage_reduction_stacks_and_still_applies_before_lethal_damage_is_checked() {
    for copies in [1_u8, 2] {
        let mut value = initial();
        value["turn"]["active"] = json!("P2");
        value["players"]["P2"]["zones"]["hand"] = json!([{"id":"dance","card":"BP02-120"}]);
        if copies == 2 {
            value["players"]["P1"]["zones"]["field"]
                .as_array_mut()
                .unwrap()
                .push(json!({"id":"second","card":"BP10-SL20"}));
        }
        let mut board = loaded(&value);
        let mut play = board
            .play_internal_card("dance", PlayerId { seat: 2 })
            .unwrap();
        while let CardPlay::Awaiting(q) = play {
            let answer = if let InputDomain::Targets(domain) = &q.domain {
                Answer::Targets(vec![domain.members[0].handle])
            } else {
                let InputDomain::DamageReplacements(options) = &q.domain else {
                    panic!("Death's Dance question");
                };
                assert_eq!(q.actor, PlayerId { seat: 1 });
                Answer::Order(options.iter().map(|option| option.handle).collect())
            };
            play = board
                .answer_internal_card(q.actor, q.token, answer)
                .unwrap();
        }
        resolved(play);
        finish_checks(&mut board);
        let after = board.projection(View::Referee).unwrap();
        assert_eq!(after["P1"]["leader"]["life"], 18_u8 + copies);
        assert!(
            after["P1"]["cemetery"]
                .as_array()
                .unwrap()
                .contains(&json!("ruzen"))
        );
    }
}
