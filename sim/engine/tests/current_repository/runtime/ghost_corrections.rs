use super::*;

fn finish_with(game: &mut Game, mut play: CardPlay, modes: &[u64]) {
    while let CardPlay::Awaiting(question) = play {
        let answer = match &question.domain {
            InputDomain::WardEntry { .. } => Answer::WardEntry(false),
            InputDomain::OptionalCost => Answer::OptionalCost(true),
            InputDomain::Modes { .. } => Answer::Modes(modes.iter().copied().map(ModeId).collect()),
            InputDomain::Targets(domain) => Answer::Targets(vec![domain.members[0].handle]),
            InputDomain::CostMaterials(domain) => {
                let most = domain
                    .cardinality
                    .maximum
                    .map_or(domain.members.len(), |n| usize::try_from(n.0).unwrap());
                Answer::CostMaterials(
                    domain
                        .members
                        .iter()
                        .take(most)
                        .map(|member| member.handle)
                        .collect(),
                )
            }
            other => panic!("unexpected decision: {other:?}"),
        };
        play = game
            .answer_internal_card(question.actor, question.token, answer)
            .unwrap();
    }
}

fn triggers(game: &mut Game) {
    loop {
        if game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
            game.resume_internal_card().unwrap();
        }
        let Some(question) = game.internal_pending_choice().unwrap() else {
            break;
        };
        let InputDomain::Pending(options) = &question.domain else {
            panic!("pending ability expected")
        };
        let step = game
            .answer_internal_card(
                question.actor,
                question.token,
                Answer::Pending(options[0].handle),
            )
            .unwrap();
        finish_with(game, step, &[1]);
    }
}

fn end_phase(game: &mut Game) {
    assert_eq!(
        game.internal_rule_action(&json!({"do":"end-phase"}))
            .unwrap()
            .outcome,
        "resolved",
        "the active player enters its end phase"
    );
    triggers(game);
}

#[test]
fn bp01_t14_every_printing_storms_and_vanishes_at_its_own_end_phase() {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["field"] = json!([
        {"id":"ghost","card":"BP01-T14"},{"id":"corrected","card":"PR-114"}
    ]);
    let mut game = game(&initial);
    let before = game.projection(View::Referee).unwrap();
    for id in ["ghost", "corrected"] {
        assert!(
            before["objects"][id]["keywords"]
                .as_array()
                .unwrap()
                .contains(&json!("疾走")),
            "{id} has storm"
        );
    }
    end_phase(&mut game);
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(state["P1"]["field"], json!([]));
    assert_eq!(state["P1"]["cemetery"], json!([]));
}

fn crest_position(card: &str, crests: usize) -> Value {
    let mut initial = draw_position();
    initial["players"]["P2"]["zones"]["field"] =
        json!([{"id":"enemy","card":"BP01-037","state":{"power":10_u8,"hp":20_u8,"max_hp":20_u8}}]);
    let extras = ["BP20-T01", "BP20-T05", "BP20-P70", "BP20-T07"];
    let mut ex = vec![json!({"id":"source","card":card})];
    for (i, no) in extras.iter().take(crests.saturating_sub(1)).enumerate() {
        ex.push(json!({"id":format!("crest-{i}"),"card":no}));
    }
    initial["players"]["P1"]["zones"]["ex"] = json!(ex);
    initial
}

#[test]
fn bp20_p67_every_printing_weakens_by_crest_threshold_at_end_phase() {
    for card in ["BP20-P67", "BP20-T08"] {
        for (crests, power) in [(2_usize, 10_u8), (3, 8), (5, 6)] {
            let mut game = game(&crest_position(card, crests));
            end_phase(&mut game);
            let state = game.projection(View::Referee).unwrap();
            assert_eq!(
                state["objects"]["enemy"]["power"], power,
                "{card} with {crests} Crests"
            );
        }
    }
}
