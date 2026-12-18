use super::*;

const PLAYER: PlayerId = PlayerId { seat: 1 };

fn finish(board: &mut Game, mut play: CardPlay, modes: &[ModeId]) {
    while let CardPlay::Awaiting(question) = play {
        let answer = match &question.domain {
            InputDomain::Modes {
                modes: available,
                count,
                ..
            } => {
                if modes == [ModeId(2)] {
                    assert_eq!(
                        available.as_slice(),
                        modes,
                        "Q2572 excludes the damage mode when there is no legal target"
                    );
                }
                assert!(
                    modes.iter().all(|mode| available.contains(mode)),
                    "printed modes must be legal in the current position"
                );
                assert_eq!(
                    *count,
                    Nat(u64::try_from(modes.len()).unwrap()),
                    "the cemetery threshold determines whether two modes are allowed"
                );
                Answer::Modes(modes.to_vec())
            }
            InputDomain::Targets(domain) => {
                Answer::Targets(domain.members.iter().map(|member| member.handle).collect())
            }
            InputDomain::OptionalCost => Answer::OptionalCost(true),
            InputDomain::WardEntry { .. } => Answer::WardEntry(false),
            other => panic!("unexpected Sephie decision {other:?}"),
        };
        play = board
            .answer_internal_card(question.actor, question.token, answer)
            .unwrap();
    }
    while board.internal_card_stage() == Some(ResumeStage::CheckTiming) {
        board.resume_internal_card().unwrap();
    }
}

fn settle(board: &mut Game, modes: &[ModeId]) {
    while let Some(question) = board.internal_pending_choice().unwrap() {
        let InputDomain::Pending(options) = &question.domain else {
            panic!("printed pending ability")
        };
        let selected = options.iter().min_by_key(|option| option.line).unwrap();
        let play = board
            .answer_internal_card(
                question.actor,
                question.token,
                Answer::Pending(selected.handle),
            )
            .unwrap();
        finish(board, play, modes);
    }
}

#[test]
fn sephie_base_all_prints_draw_only_for_the_actual_eight_prison_material() {
    for (number, selected, draws) in [
        ("BP19-038", "BP19-040", true),
        ("BP19-SL10", "BP01-171", false),
        ("PR-557", "BP19-040", true),
    ] {
        let mut initial = draw_position();
        let eight_prison_zone = if number == "PR-557" { "ex" } else { "hand" };
        let other_zone = if eight_prison_zone == "hand" {
            "ex"
        } else {
            "hand"
        };
        initial["players"]["P1"]["zones"][eight_prison_zone] =
            json!([{"id":"eight","card":"BP19-040"}]);
        initial["players"]["P1"]["zones"][other_zone] = json!([{"id":"other","card":"BP01-171"}]);
        initial["players"]["P1"]["zones"]["hand"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"source","card":number}));
        initial["players"]["P1"]["zones"]["deck"] = json!([{"id":"drawn","card":"BP01-171"}]);
        let mut board = game(&initial);
        let ability = selection().current[number]
            .program
            .card()
            .abilities
            .iter()
            .find(|ability| ability.node.qualification == AbilityQualification::Fusion)
            .unwrap()
            .node
            .id;
        let CardPlay::Awaiting(question) = board
            .activate_internal_card("source", ability, PLAYER)
            .unwrap()
        else {
            panic!("Fusion materials")
        };
        let InputDomain::CostMaterials(domain) = &question.domain else {
            panic!("material choice")
        };
        assert_eq!(
            domain.members.len(),
            2,
            "both follower materials are eligible"
        );
        assert!(
            board.internal_decision(View::P2).is_none(),
            "the opponent cannot see the Fusion candidates"
        );
        let handle = domain
            .members
            .iter()
            .find(|member| member.card.as_deref() == Some(selected))
            .unwrap()
            .handle;
        let play = board
            .answer_internal_card(
                question.actor,
                question.token,
                Answer::CostMaterials(vec![handle]),
            )
            .unwrap();
        finish(&mut board, play, &[]);
        let fused = board.projection(View::Referee).unwrap();
        assert_eq!(
            fused["P1"]["deck"],
            if draws { json!([]) } else { json!(["drawn"]) },
            "{number} draws only for a paid Eight-Prison follower"
        );
        assert_eq!(
            fused["P1"]["cemetery"],
            if draws {
                json!(["eight"])
            } else {
                json!(["other"])
            },
            "only the chosen material is paid"
        );
        assert_eq!(
            fused["objects"]["source"]["counters"]["融合カウンター"], 1_u8,
            "both qualifying and nonqualifying materials add a Fusion counter"
        );
        let from_ex = board.play_internal_card("source", PLAYER).unwrap();
        finish(&mut board, from_ex, &[]);
        settle(&mut board, &[]);
        let entered = board.projection(View::Referee).unwrap();
        assert_eq!(
            entered["objects"]["source"]["counters"]["融合カウンター"], 0_u8,
            "the Fanfare pays the carried Fusion counter"
        );
        assert_eq!(
            entered["P1"]["field"].as_array().unwrap().len(),
            2,
            "the paid Fanfare creates one experiment"
        );
    }
}
