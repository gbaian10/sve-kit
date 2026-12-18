use super::*;
use sve_engine::game::internal::DecisionView;

fn awaiting(play: CardPlay) -> DecisionView {
    let CardPlay::Awaiting(fanfare) = play else {
        panic!("expected declaration")
    };
    fanfare
}

fn trigger(game: &mut Game, card: &str) -> CardPlay {
    let pending = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &pending.domain else {
        panic!("pending ability")
    };
    let option = options.iter().find(|option| option.card == card).unwrap();
    game.answer_internal_card(pending.actor, pending.token, Answer::Pending(option.handle))
        .unwrap()
}

#[test]
fn dsd01a_015_mode_two_requires_a_cemetery_academy_spell_before_counting_five_cards() {
    for (eligible, count) in [(false, 5_usize), (true, 4), (true, 5)] {
        let mut initial = draw_position();
        initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":"DSD01a-015"}]);
        let followers = count - usize::from(eligible);
        let mut grave = (0..followers)
            .map(|i| json!({"id":format!("academy-{i}"),"card":"DSD01a-002"}))
            .collect::<Vec<_>>();
        if eligible {
            grave.push(json!({"id":"returned","card":"DSD01a-009"}));
        }
        grave.push(json!({"id":"wrong-trait","card":"CP02-068"}));
        initial["players"]["P1"]["zones"]["cemetery"] = json!(grave);
        initial["players"]["P1"]["zones"]["ex"] = json!([{"id":"outside","card":"DSD01a-009"}]);
        initial["players"]["P2"]["zones"]["cemetery"] =
            json!([{"id":"foreign","card":"DSD01a-009"}]);
        let mut game = game(&initial);
        assert!(matches!(
            game.play_internal_card("source", PlayerId { seat: 1 })
                .unwrap(),
            CardPlay::Entered(_)
        ));
        let question = awaiting(trigger(&mut game, "DSD01a-015"));
        let InputDomain::Modes { modes, .. } = &question.domain else {
            panic!("formal mode")
        };
        assert_eq!(
            modes.contains(&ModeId(2)),
            eligible,
            "Q1588 removes the mode when its required target is absent"
        );
        if !eligible {
            let before = game.projection(View::Referee).unwrap();
            game.answer_internal_card(
                question.actor,
                question.token,
                Answer::Modes(vec![ModeId(2)]),
            )
            .unwrap_err();
            assert_eq!(game.projection(View::Referee).unwrap(), before);
            resolved(
                game.answer_internal_card(
                    question.actor,
                    question.token,
                    Answer::Modes(vec![ModeId(1)]),
                )
                .unwrap(),
            );
            let state = game.projection(View::Referee).unwrap();
            assert_eq!(state["P1"]["ex"].as_array().unwrap().len(), 2);
            assert_eq!(state["P1"]["hand"], json!([]));
            continue;
        }
        let target = awaiting(
            game.answer_internal_card(
                question.actor,
                question.token,
                Answer::Modes(vec![ModeId(2)]),
            )
            .unwrap(),
        );
        let InputDomain::Targets(domain) = &target.domain else {
            panic!("required cemetery target")
        };
        assert_eq!(domain.members.len(), 1);
        assert_eq!(domain.members[0].card.as_deref(), Some("DSD01a-009"));
        resolved(
            game.answer_internal_card(
                target.actor,
                target.token,
                Answer::Targets(vec![domain.members[0].handle]),
            )
            .unwrap(),
        );
        let state = game.projection(View::Referee).unwrap();
        assert_eq!(
            state["P1"]["hand"],
            if count == 5 {
                json!(["returned"])
            } else {
                json!([])
            }
        );
        assert_eq!(state["P2"]["cemetery"], json!(["foreign"]));
    }
}
