use super::*;
use sve_engine::game::internal::DecisionView;

fn game(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "printed-move-followup",
    )
    .unwrap()
}

fn position(card: &str, pp: u8) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["pp"] = json!({"current":pp,"max":pp});
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":card}]);
    initial["players"]["P2"]["zones"]["field"] = json!([
        {"id":"enemy","card":"CP03-013","state":{"acted":true,"power":0_u8,"hp":20_u8,"max_hp":20_u8}}
    ]);
    initial
}

fn awaiting(play: CardPlay) -> DecisionView {
    let CardPlay::Awaiting(q) = play else {
        panic!("printed movement choice");
    };
    q
}

fn trigger(board: &mut Game, card: &str, line: u64) -> CardPlay {
    if board.internal_card_stage() == Some(ResumeStage::CheckTiming) {
        board.resume_internal_card().unwrap();
    }
    let q = board.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &q.domain else {
        panic!("printed pending ability");
    };
    let handle = options
        .iter()
        .find(|o| o.card == card && o.line == line)
        .unwrap()
        .handle;
    board
        .answer_internal_card(q.actor, q.token, Answer::Pending(handle))
        .unwrap()
}

fn select(board: &mut Game, q: &DecisionView, card: &str) -> CardPlay {
    let InputDomain::Targets(domain) = &q.domain else {
        panic!("printed target or evolution form");
    };
    assert_eq!(
        domain.members.len(),
        1,
        "only the printed eligible card is available"
    );
    assert_eq!(
        domain.members[0].card.as_deref(),
        Some(card),
        "kind, class, trait, original or current cost filters apply"
    );
    let before = board.projection(View::Referee).unwrap();
    board
        .answer_internal_card(PlayerId { seat: 2 }, q.token, Answer::Targets(vec![]))
        .unwrap_err();
    board
        .answer_internal_card(q.actor, q.token, Answer::Targets(vec![u64::MAX]))
        .unwrap_err();
    assert_eq!(
        board.projection(View::Referee).unwrap(),
        before,
        "foreign actors and forged handles preserve state"
    );
    board
        .answer_internal_card(
            q.actor,
            q.token,
            Answer::Targets(vec![domain.members[0].handle]),
        )
        .unwrap()
}

fn checks(board: &mut Game) {
    if board.internal_card_stage() == Some(ResumeStage::CheckTiming) {
        board.resume_internal_card().unwrap();
    }
    assert!(
        board.internal_pending_choice().unwrap().is_none(),
        "all actual immediate printed triggers have resolved"
    );
}

fn keyword(view: &Value, id: &str, name: &str) -> bool {
    view["objects"][id]["keywords"]
        .as_array()
        .unwrap()
        .contains(&json!(name))
}

fn blaster_evolves(board: &mut Game) {
    let form_choice = awaiting(trigger(board, "CSD03a-003", 3));
    assert!(
        board.internal_decision(View::P2).is_none(),
        "the evolution deck stays private"
    );
    resolved(select(board, &form_choice, "CSD03a-004"));
    let damage_targets = awaiting(trigger(board, "CSD03a-004", 2));
    resolved(select(board, &damage_targets, "CP03-013"));
    checks(board);
}

#[test]
fn both_blessings_use_current_cost_and_the_real_revived_blaster_keeps_ward_through_evolution() {
    for printing in ["BP01-115", "PR-012"] {
        let mut initial = position(printing, 6);
        initial["players"]["P1"]["zones"]["cemetery"] = json!([
            {"id":"found","card":"CSD03a-003","state":{"cost":8_u8}},
            {"id":"too-expensive-now","card":"CP03-037","state":{"cost":9_u8}},
            {"id":"spell","card":"CSD03a-007"}
        ]);
        initial["players"]["P1"]["zones"]["evolve_deck"] =
            json!([{"id":"blade-form","card":"CSD03a-004"}]);
        let mut board = game(&initial);
        let q = awaiting(
            board
                .play_internal_card("source", PlayerId { seat: 1 })
                .unwrap(),
        );
        resolved(select(&mut board, &q, "CSD03a-003"));
        let before = board.projection(View::Referee).unwrap();
        assert!(
            keyword(&before, "found", "守護"),
            "the actual revived generation receives Ward"
        );
        assert!(
            before["P1"]["cemetery"]
                .as_array()
                .unwrap()
                .contains(&json!("source")),
            "the spell finishes in the cemetery before the revived follower's fanfare, Q247"
        );
        blaster_evolves(&mut board);
        let view = board.projection(View::Referee).unwrap();
        assert!(
            keyword(&view, "found", "守護"),
            "evolution retains the granted Ward, Q272"
        );
        assert_eq!(
            view["objects"]["found"]["power"], 4_u8,
            "the real evolved Blaster's printed attack replaces the base"
        );
        assert_eq!(
            view["objects"]["found"]["generation"], 1_u8,
            "evolution does not create another movement generation"
        );
        assert_eq!(
            view["objects"]["enemy"]["hp"], 18_u8,
            "its real evolution ability deals twice the one Royal Paladin follower"
        );
        assert_eq!(
            view["P1"]["pp"]["current"], 0_u8,
            "the spell costs six and the ability evolution has no intrinsic payment"
        );
    }
}
