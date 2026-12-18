use super::*;

fn rules_game(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "damage-prevent-cards",
    )
    .unwrap()
}

fn finish(game: &mut Game, mut play: CardPlay, mode: usize, optional: bool) -> CardPlay {
    while let CardPlay::Awaiting(question) = play {
        let answer = match &question.domain {
            InputDomain::DeclareName(_) => panic!("unexpected card name declaration"),
            InputDomain::DiceReroll { .. } => panic!("unexpected fixture dice reroll"),
            InputDomain::WardEntry { .. } => Answer::WardEntry(false),
            InputDomain::OptionalCost => Answer::OptionalCost(optional),
            InputDomain::TokenCapacity { choices } => {
                assert_eq!(
                    choices.len(),
                    1,
                    "the printed single token has one complete allocation"
                );
                Answer::TokenCapacity(0)
            }
            InputDomain::Modes { modes, .. } => Answer::Modes(vec![modes[mode]]),
            InputDomain::Targets(domain) => Answer::Targets(vec![domain.members[0].handle]),
            InputDomain::CostMaterials(domain) => {
                Answer::CostMaterials(vec![domain.members[0].handle])
            }
            InputDomain::Abilities(_)
            | InputDomain::ResourceEntryPayment { .. }
            | InputDomain::Quick { .. }
            | InputDomain::BeforeDraw
            | InputDomain::Pending(_)
            | InputDomain::TriggerQuota(_)
            | InputDomain::Integer(_)
            | InputDomain::Order(_)
            | InputDomain::DriveTrigger { .. }
            | InputDomain::Search(_)
            | InputDomain::SearchPartition(_)
            | InputDomain::Distribution(_)
            | InputDomain::SearchReplacement
            | InputDomain::DamageReplacements(_) => panic!("unexpected card decision"),
        };
        play = game
            .answer_internal_card(question.actor, question.token, answer)
            .unwrap();
    }
    play
}

fn pending_with_options(game: &mut Game, number: &str, mode: usize, optional: bool) -> CardPlay {
    let question = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = question.domain else {
        panic!("printed trigger");
    };
    let option = options.iter().find(|option| option.card == number).unwrap();
    let play = game
        .answer_internal_card(
            question.actor,
            question.token,
            Answer::Pending(option.handle),
        )
        .unwrap();
    let play = finish(game, play, mode, optional);
    if game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
        game.resume_internal_card().unwrap();
    }
    play
}

fn pending(game: &mut Game, number: &str) {
    resolved(pending_with_options(game, number, 0, false));
}

fn pass_quick(game: &mut Game) {
    for _ in 0_u8..4 {
        let Some(question) = game.internal_quick_choice().unwrap() else {
            return;
        };
        game.answer_internal_card(question.actor, question.token, Answer::Quick(None))
            .unwrap();
    }
    panic!("Quick window did not close");
}

#[test]
fn bp02_019_all_printings_really_evolve_and_prevent_retaliation() {
    for number in [
        "BP02-019",
        "BP02-SL05",
        "SD07-007",
        "SP01-015",
        "SP01-SL15",
        "SP01-SP10",
        "SP01-U09",
    ] {
        let mut initial = draw_position();
        initial["players"]["P1"]["zones"]["field"] = json!([{"id":"albert","card":"BP02-018"}]);
        initial["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"form","card":number}]);
        initial["players"]["P2"]["zones"]["field"] =
            json!([{"id":"enemy","card":"BP01-037","state":{"acted":true}}]);
        let mut game = rules_game(&initial);
        let evolution = game
            .internal_rule_action(
                &json!({"do":"evolve","source":"albert","evolve_card":"form","pay":{"pp":3_u8}}),
            )
            .unwrap();
        assert_eq!(evolution.outcome, "resolved");
        pending(&mut game, number);
        game.internal_rule_action(&json!({"do":"attack","attacker":"albert","target":"enemy"}))
            .unwrap();
        pending(&mut game, number);
        pass_quick(&mut game);
        let first = game.projection(View::Referee).unwrap();
        assert_eq!(
            first["objects"]["albert"]["damage"], 0_u8,
            "the five-power defender cannot retaliate"
        );
        assert_eq!(
            first["objects"]["albert"]["acted"], false,
            "the printed once-per-turn attack ability stands Albert"
        );
        assert_eq!(first["objects"]["enemy"]["damage"], 3_u8);
        game.internal_rule_action(&json!({"do":"attack","attacker":"albert","target":"P2.leader"}))
            .unwrap();
        assert!(
            game.internal_pending_choice().unwrap().is_none(),
            "the stand trigger is once per turn"
        );
        pass_quick(&mut game);
        let second = game.projection(View::Referee).unwrap();
        assert_eq!(second["P2"]["leader"]["life"], 17_u8);
        assert_eq!(second["objects"]["albert"]["acted"], true);
        assert_eq!(second["P1"]["pp"]["current"], 7_u8);
        assert_eq!(second["P1"]["evolve_deck"], json!([]));
    }
}

#[test]
fn bp10_056_all_printings_keep_both_choices_and_the_official_awakened_boundary() {
    for number in ["BP10-056", "BP10-SL14", "PR-344"] {
        for (maximum, mode, expected_maximum, expected_current, expected_life, expected_field) in [
            (6_u8, 0_usize, 7_u8, 3_u8, 10_u8, 1_usize),
            (6, 1, 6, 1, 10, 1),
            (7, 1, 7, 2, 12, 2),
        ] {
            let mut initial = draw_position();
            initial["players"]["P1"]["leader"]["life"] = json!(10_u8);
            initial["players"]["P1"]["pp"] = json!({"max":maximum,"current":maximum});
            initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"aila","card":number}]);
            let mut game = rules_game(&initial);
            let play = game.play_internal_card("aila", actor()).unwrap();
            assert!(matches!(
                finish(&mut game, play, mode, false),
                CardPlay::Entered(_)
            ));
            if game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
                game.resume_internal_card().unwrap();
            }
            resolved(pending_with_options(&mut game, number, mode, false));
            let state = game.projection(View::Referee).unwrap();
            assert_eq!(state["P1"]["pp"]["max"], expected_maximum);
            assert_eq!(state["P1"]["pp"]["current"], expected_current);
            assert_eq!(
                state["P1"]["leader"]["life"], expected_life,
                "Q1308 puts both token and healing inside Awakened"
            );
            assert_eq!(
                state["P1"]["field"].as_array().unwrap().len(),
                expected_field
            );
        }
    }
}

#[test]
fn bp12_109_evolution_captures_only_the_opposing_followers() {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["field"] =
        json!([{"id":"singer","card":"BP12-108"},{"id":"ally","card":"BP01-037"}]);
    initial["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"form","card":"BP12-109"}]);
    initial["players"]["P2"]["zones"]["field"] =
        json!([{"id":"enemy","card":"BP01-037","state":{"acted":true}}]);
    let mut game = rules_game(&initial);
    game.internal_rule_action(
        &json!({"do":"evolve","source":"singer","evolve_card":"form","pay":{"pp":1_u8}}),
    )
    .unwrap();
    pending(&mut game, "BP12-109");
    game.internal_rule_action(&json!({"do":"attack","attacker":"ally","target":"enemy"}))
        .unwrap();
    pass_quick(&mut game);
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(
        state["objects"]["ally"]["damage"], 0_u8,
        "the captured enemy cannot retaliate"
    );
    assert_eq!(
        state["P2"]["cemetery"],
        json!(["enemy"]),
        "the allied five damage was not prohibited"
    );
    assert_eq!(state["P1"]["pp"]["current"], 9_u8);
}

#[test]
fn bp18_t10_both_real_token_printings_create_their_complete_named_clone_at_end_phase() {
    for number in ["BP18-T10", "BP18-P56"] {
        let mut initial = draw_position();
        initial["players"]["P1"]["zones"]["field"] = json!([{"id":"clone","card":number}]);
        let mut game = rules_game(&initial);
        game.internal_rule_action(&json!({"do":"end-phase"}))
            .unwrap();
        pending(&mut game, number);
        let state = game.projection(View::Referee).unwrap();
        assert_eq!(state["P1"]["field"].as_array().unwrap().len(), 2);
        let clone = state["P1"]["field"]
            .as_array()
            .unwrap()
            .iter()
            .find(|id| **id != json!("clone"))
            .unwrap()
            .as_str()
            .unwrap();
        assert_eq!(state["objects"][clone]["name"], "分身の術・煤木万裁");
        assert_eq!(state["objects"][clone]["power"], 5_u8);
        assert!(
            game.internal_pending_choice().unwrap().is_none(),
            "a token arriving during end phase does not replay that phase's start"
        );
    }
}
