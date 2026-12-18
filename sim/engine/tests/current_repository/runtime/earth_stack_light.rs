use super::*;
use sve_engine::game::internal::InstructionOutcome;

fn position(card: &str) -> Value {
    let mut initial = draw_position();
    let zone = if matches!(card, "BP21-T04" | "BP21-T05") {
        "ex"
    } else {
        "hand"
    };
    initial["players"]["P1"]["zones"][zone] = json!([{"id":"source","card":card}]);
    for seat in ["P1", "P2"] {
        initial["players"][seat]["zones"]["deck"] = json!([
            {"id":format!("{seat}-draw0"),"card":"BP01-037"},
            {"id":format!("{seat}-draw1"),"card":"BP01-037"},
            {"id":format!("{seat}-draw2"),"card":"BP01-037"}
        ]);
    }
    initial
}

fn enter(game: &mut Game) {
    let CardPlay::Entered(entry) = game
        .play_internal_card("source", PlayerId { seat: 1 })
        .unwrap()
    else {
        panic!("printed amulet entry");
    };
    assert_eq!(
        game.projection(View::Referee).unwrap()["objects"]["source"]["counters"]["スタックカウンター"],
        1_u8,
        "Stack enters with one counter"
    );
    if entry.resume == ResumeStage::CheckTiming {
        game.resume_internal_card().unwrap();
    }
}

fn fanfare(game: &mut Game, card: &str, mode: usize) -> Activation {
    let pending = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &pending.domain else {
        panic!("printed Fanfare");
    };
    let option = options.iter().find(|option| option.card == card).unwrap();
    let mut play = game
        .answer_internal_card(pending.actor, pending.token, Answer::Pending(option.handle))
        .unwrap();
    while let CardPlay::Awaiting(question) = play {
        let answer = match &question.domain {
            InputDomain::Targets(domain) => {
                assert_eq!(
                    domain.members.len(),
                    1,
                    "the printed filters leave one legal target"
                );
                Answer::Targets(vec![domain.members[0].handle])
            }
            InputDomain::Modes { modes, .. } => Answer::Modes(vec![modes[mode]]),
            InputDomain::WardEntry { .. } => Answer::WardEntry(false),
            _ => panic!("unexpected Fanfare decision"),
        };
        play = game
            .answer_internal_card(question.actor, question.token, answer)
            .unwrap();
    }
    let result = resolved(play);
    game.resume_internal_card().unwrap();
    result
}

#[test]
fn bp04_056_privately_looks_at_one_card_without_drawing_or_reordering() {
    for card in ["BP04-056", "BP04-P15"] {
        let mut game = game(&position(card));
        enter(&mut game);
        let result = fanfare(&mut game, card, 0);
        assert!(result.progress.receipts.values().any(
            |receipt| matches!(receipt, InstructionOutcome::Look(look) if look.looked.len() == 1)
        ));
        let owner = game.projection(View::P1).unwrap();
        let opponent = game.projection(View::P2).unwrap();
        assert_eq!(owner["objects"]["P1-draw0"]["card"], "BP01-037");
        assert_eq!(opponent["objects"]["P1-draw0"], Value::Null);
        assert_eq!(owner["P1"]["hand"], json!([]));
        assert_eq!(
            game.projection(View::Referee).unwrap()["P1"]["deck"],
            json!(["P1-draw0", "P1-draw1", "P1-draw2"])
        );
    }
}
