use super::*;

use sve_engine::game::internal::SearchAnswer;

fn position(number: &str) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":number}]);
    initial["players"]["P1"]["zones"]["field"] = json!([]);
    initial["players"]["P1"]["zones"]["deck"] = json!([
        {"id":"d1","card":"BP01-171"}, {"id":"d2","card":"BP01-171"},
        {"id":"d3","card":"BP01-171"}, {"id":"d4","card":"BP01-171"}
    ]);
    initial
}

fn finish(board: &mut Game, mut step: CardPlay, mode: u64) {
    while let CardPlay::Awaiting(question) = step {
        let answer = match &question.domain {
            InputDomain::WardEntry { .. } => Answer::WardEntry(false),
            InputDomain::OptionalCost => Answer::OptionalCost(true),
            InputDomain::Modes { .. } => Answer::Modes(vec![ModeId(mode)]),
            InputDomain::Targets(domain) => {
                Answer::Targets(domain.members.iter().take(1).map(|m| m.handle).collect())
            }
            InputDomain::Search(domain) => Answer::Search(SearchAnswer::Ungrouped(
                domain.cards.iter().take(1).map(|m| m.handle).collect(),
            )),
            InputDomain::Order(cards) => {
                Answer::Order(cards.iter().rev().map(|m| m.handle).collect())
            }
            InputDomain::CostMaterials(domain) => {
                assert!(
                    domain.members.iter().all(|m| m.player == question.actor),
                    "opponents cannot pay the acting player's material cost"
                );
                Answer::CostMaterials(
                    domain
                        .members
                        .iter()
                        .take(usize::try_from(domain.cardinality.minimum.0).unwrap())
                        .map(|m| m.handle)
                        .collect(),
                )
            }
            _ => panic!("unexpected decision domain"),
        };
        step = board
            .answer_internal_card(question.actor, question.token, answer)
            .unwrap();
    }
}

fn settle(board: &mut Game, mode: u64) {
    loop {
        if board.internal_card_stage() == Some(ResumeStage::CheckTiming) {
            board.resume_internal_card().unwrap();
        }
        let Some(question) = board.internal_pending_choice().unwrap() else {
            break;
        };
        let InputDomain::Pending(options) = &question.domain else {
            panic!("pending ability expected")
        };
        let step = board
            .answer_internal_card(
                question.actor,
                question.token,
                Answer::Pending(options[0].handle),
            )
            .unwrap();
        finish(board, step, mode);
    }
}

fn play(board: &mut Game, mode: u64) {
    let step = board.play_internal_card("source", actor()).unwrap();
    finish(board, step, mode);
    settle(board, mode);
}

#[test]
fn bp05_079_discards_from_the_destroyed_followers_controller() {
    let mut initial = position("BP05-079");
    initial["players"]["P2"]["zones"]["field"] =
        json!([{"id":"enemy","card":"BP01-037","owner":"P1"}]);
    initial["players"]["P2"]["zones"]["hand"] = json!([{"id":"hidden","card":"BP01-171"}]);
    let mut board = game(&initial);
    play(&mut board, 1);
    let state = board.projection(View::Referee).unwrap();
    assert_eq!(state["P1"]["cemetery"], json!(["enemy", "source"]));
    assert_eq!(state["P2"]["hand"], json!([]));
    assert_eq!(state["P2"]["cemetery"], json!(["hidden"]));
}
