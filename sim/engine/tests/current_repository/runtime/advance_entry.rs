use super::*;
use sve_engine::EngineFailure;
use sve_engine::game::internal::DecisionView;

const PRINTINGS: [(&str, &str); 3] = [
    ("BP14-018", "BP14-019"),
    ("BP14-SL04", "BP14-SL05"),
    ("BP22-R03", "BP22-R04"),
];

fn game(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "printed-advance-entry",
    )
    .unwrap()
}

fn position(base: &str, form: &str, feast: u8, royal: u8) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["pp"] = json!({"current":3_u8,"max":4_u8});
    initial["players"]["P1"]["ep"] = json!(1_u8);
    initial["players"]["P1"]["zones"]["field"] = json!([
        {"id":"source","card":base},{"id":"second","card":base}
    ]);
    initial["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"incoming","card":form}]);
    let mut grave = (0..feast)
        .map(|n| json!({"id":format!("feast-{n}"),"card":"BP14-025"}))
        .collect::<Vec<_>>();
    grave.extend((0..royal).map(
        |n| json!({"id":format!("royal-{n}"),"card":if n == 0 {"CSD03a-007"} else {"CP03-037"}}),
    ));
    initial["players"]["P1"]["zones"]["cemetery"] = json!(grave);
    initial["players"]["P2"]["zones"]["field"] = json!([
        {"id":"enemy","card":"CP03-013","state":{"hp":20_u8,"max_hp":20_u8,"power":0_u8}}
    ]);
    initial
}

fn awaiting(play: CardPlay) -> DecisionView {
    let CardPlay::Awaiting(q) = play else {
        panic!("printed decision");
    };
    q
}

fn checks(board: &mut Game) {
    if board.internal_card_stage() == Some(ResumeStage::CheckTiming) {
        board.resume_internal_card().unwrap();
    }
}

fn advance(board: &mut Game, base: &str, form: &str, accept: bool) {
    let q = awaiting(
        board
            .activate_internal_card("source", ability(base, 0), PlayerId { seat: 1 })
            .unwrap(),
    );
    let InputDomain::ResourceEntryPayment {
        materials,
        ep_allowed,
    } = &q.domain
    else {
        panic!("Advance payment");
    };
    assert_eq!(
        materials.members.len(),
        0,
        "Advance cannot consume resource materials"
    );
    assert!(
        *ep_allowed,
        "the available EP may replace one of the four PP"
    );
    let q = awaiting(
        board
            .answer_internal_card(
                q.actor,
                q.token,
                Answer::ResourceEntryPayment {
                    materials: vec![],
                    use_ep: true,
                },
            )
            .unwrap(),
    );
    let InputDomain::Targets(domain) = &q.domain else {
        panic!("private named Advance");
    };
    assert_eq!(
        domain.members.len(),
        1,
        "only the printed eligible object is offered"
    );
    assert_eq!(
        domain.members[0].card.as_deref(),
        Some(form),
        "the selected resource is the printed named Advance form"
    );
    assert_eq!(
        domain.cardinality.minimum,
        Nat(0),
        "putting the named Advance onto the field is optional"
    );
    assert!(
        board.internal_decision(View::P2).is_none(),
        "the unselected evolve deck remains private"
    );
    let handles = if accept {
        vec![domain.members[0].handle]
    } else {
        vec![]
    };
    resolved(
        board
            .answer_internal_card(q.actor, q.token, Answer::Targets(handles))
            .unwrap(),
    );
}

#[test]
fn cemetery_card_thresholds_and_declining_entry_keep_the_printed_payment_and_quota() {
    for (feast, royal, legal) in [(4, 0, false), (0, 9, false), (5, 0, true), (0, 10, true)] {
        let base = "BP14-018";
        let mut initial = position(base, "BP14-019", feast, royal);
        initial["players"]["P1"]["pp"] = json!({"current":7_u8,"max":7_u8});
        let mut board = game(&initial);
        if !legal {
            let before = board.projection(View::Referee).unwrap();
            let error = board
                .activate_internal_card("source", ability(base, 0), PlayerId { seat: 1 })
                .unwrap_err();
            assert!(
                matches!(error, EngineFailure::IllegalPlay(_)),
                "the cemetery card prerequisite fails before payment"
            );
            assert_eq!(
                board.projection(View::Referee).unwrap(),
                before,
                "a failed prerequisite pays nothing"
            );
            assert!(
                board.internal_decision(View::P1).is_none(),
                "a failed prerequisite asks no payment question"
            );
            continue;
        }
        advance(&mut board, base, "BP14-019", false);
        checks(&mut board);
        assert!(
            board.internal_pending_choice().unwrap().is_none(),
            "all immediate printed triggers have resolved"
        );
        let before = board.projection(View::Referee).unwrap();
        assert_eq!(
            before["P1"]["pp"]["current"], 4_u8,
            "declining entry does not refund the three paid PP"
        );
        assert_eq!(
            before["P1"]["ep"], 0_u8,
            "declining entry does not refund the paid EP"
        );
        assert_eq!(
            before["P1"]["banish"],
            json!(["source"]),
            "declining entry does not undo self-banish"
        );
        assert_eq!(
            before["objects"]["incoming"]["generation"], 0_u8,
            "an unchosen resource never enters the field"
        );
        let error = board
            .activate_internal_card("second", ability(base, 0), PlayerId { seat: 1 })
            .unwrap_err();
        assert!(
            matches!(error, EngineFailure::IllegalPlay(_)),
            "a second Advance is forbidden despite sufficient remaining PP"
        );
        assert_eq!(
            board.projection(View::Referee).unwrap(),
            before,
            "the remaining four PP suffice, but the shared evolution quota is spent, Q1878"
        );
    }
}

#[test]
fn an_opposing_live_aura_suppresses_the_advance_fanfare_without_refunding_entry_costs() {
    for (base, form) in PRINTINGS {
        let mut initial = position(base, form, 5, 0);
        initial["players"]["P2"]["zones"]["field"] = json!([
            {"id":"enemy","card":"BP22-R18","state":{"hp":20_u8,"max_hp":20_u8,"power":0_u8}}
        ]);
        let mut board = game(&initial);
        advance(&mut board, base, form, true);
        checks(&mut board);
        assert!(
            board.internal_pending_choice().unwrap().is_none(),
            "the live opposing aura prevents the Advance form's fanfare occurrence"
        );
        let view = board.projection(View::Referee).unwrap();
        assert_eq!(
            view["P1"]["field"],
            json!(["second", "incoming"]),
            "the Advance enters normally but its prohibited fanfare creates no tokens"
        );
        assert_eq!(
            view["P1"]["pp"]["current"], 0_u8,
            "suppressing a later trigger does not refund entry PP"
        );
        assert_eq!(
            view["P1"]["ep"], 0_u8,
            "suppressing a later trigger does not refund EP"
        );
        assert_eq!(
            view["P1"]["banish"],
            json!(["source"]),
            "the base still pays its printed self-banish"
        );
        assert_eq!(
            view["objects"]["incoming"]["generation"], 1_u8,
            "a prohibited fanfare does not undo the actual field entry"
        );
    }
}
