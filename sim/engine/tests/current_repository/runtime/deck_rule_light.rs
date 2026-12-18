use super::*;
use sve_engine::game::internal::SearchAnswer;

fn position() -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["leader"]["class"] = json!("ウィッチ");
    initial["players"]["P2"]["zones"]["field"] = json!([
        {"id":"enemy","card":"BP01-037","state":{"power":10_u8,"hp":10_u8,"max_hp":10_u8,"acted":true}}
    ]);
    initial
}

fn finish(board: &mut Game, mut play: CardPlay) {
    while let CardPlay::Awaiting(q) = play {
        let answer = match &q.domain {
            InputDomain::DeclareName(_) => panic!("unexpected card name declaration"),
            InputDomain::DiceReroll { .. } => panic!("unexpected fixture dice reroll"),
            InputDomain::Targets(d) => {
                Answer::Targets(d.members.iter().take(1).map(|m| m.handle).collect())
            }
            InputDomain::CostMaterials(d) => Answer::CostMaterials(
                d.members
                    .iter()
                    .take(usize::try_from(d.cardinality.minimum.0).unwrap())
                    .map(|m| m.handle)
                    .collect(),
            ),
            InputDomain::Search(d) => Answer::Search(SearchAnswer::Ungrouped(
                d.cards.iter().take(1).map(|m| m.handle).collect(),
            )),
            InputDomain::OptionalCost => Answer::OptionalCost(true),
            InputDomain::WardEntry { .. } => Answer::WardEntry(false),
            InputDomain::Order(cards) => Answer::Order(cards.iter().map(|m| m.handle).collect()),
            InputDomain::Integer(bounds) => {
                Answer::Integer(bounds.maximum.unwrap_or(bounds.minimum))
            }
            InputDomain::Modes { modes, .. } => Answer::Modes(vec![modes[0]]),
            InputDomain::TokenCapacity { .. } => Answer::TokenCapacity(0),
            InputDomain::Abilities(_)
            | InputDomain::ResourceEntryPayment { .. }
            | InputDomain::Quick { .. }
            | InputDomain::BeforeDraw
            | InputDomain::Pending(_)
            | InputDomain::TriggerQuota(_)
            | InputDomain::DamageReplacements(_)
            | InputDomain::DriveTrigger { .. }
            | InputDomain::SearchPartition(_)
            | InputDomain::Distribution(_)
            | InputDomain::SearchReplacement => panic!("unexpected card decision"),
        };
        play = board
            .answer_internal_card(q.actor, q.token, answer)
            .unwrap();
    }
}

fn checks(board: &mut Game) {
    for _ in 0_u8..100 {
        if board.internal_card_stage() == Some(ResumeStage::CheckTiming) {
            board.resume_internal_card().unwrap();
            continue;
        }
        if let Some(q) = board.internal_pending_choice().unwrap() {
            let InputDomain::Pending(options) = &q.domain else {
                panic!("pending")
            };
            let step = board
                .answer_internal_card(q.actor, q.token, Answer::Pending(options[0].handle))
                .unwrap();
            finish(board, step);
            continue;
        }
        if let Some(q) = board.internal_quick_choice().unwrap() {
            let step = board
                .answer_internal_card(q.actor, q.token, Answer::Quick(None))
                .unwrap();
            finish(board, step);
            continue;
        }
        return;
    }
    panic!("card checks did not settle");
}

fn play(board: &mut Game, id: &str) {
    let step = board.play_internal_card(id, PlayerId { seat: 1 }).unwrap();
    finish(board, step);
    checks(board);
}

#[test]
fn mizer_searches_a_spell_loots_and_discounts_only_at_spellchain_five() {
    for grave in [0_u8, 5] {
        let mut initial = position();
        initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"mizer","card":"BP11-SL09"}]);
        initial["players"]["P1"]["zones"]["cemetery"] = json!(
            (0..grave)
                .map(|n| json!({"id":format!("old{n}"),"card":"BP11-045"}))
                .collect::<Vec<_>>()
        );
        initial["players"]["P1"]["zones"]["deck"] = json!([
            {"id":"fire","card":"BP11-P12"},{"id":"draw0","card":"BP01-171"},{"id":"draw1","card":"BP01-171"}
        ]);
        let mut board = game(&initial);
        play(&mut board, "mizer");
        let searched = board.projection(View::Referee).unwrap();
        assert_eq!(searched["P1"]["field"].as_array().unwrap().len(), 2);
        assert_eq!(searched["P1"]["ex"], json!(["fire"]));
        assert_eq!(searched["P1"]["pp"]["current"], 8_u8);
        play(&mut board, "fire");
        let state = board.projection(View::Referee).unwrap();
        assert_eq!(
            state["P1"]["pp"]["current"],
            if grave == 5 { 8_u8 } else { 7 }
        );
        assert_eq!(state["P1"]["hand"].as_array().unwrap().len(), 0);
        assert_eq!(state["P1"]["deck"].as_array().unwrap().len(), 1);
        assert_eq!(
            state["P1"]["cemetery"].as_array().unwrap().len(),
            usize::from(grave) + 2
        );
        assert_eq!(
            state["P2"]["leader"]["life"],
            if grave == 5 { 16_u8 } else { 20 }
        );
    }
}

#[test]
fn burzents_end_phase_places_only_an_onion_and_returns_other_cards() {
    for top in ["BP09-049", "BP01-171"] {
        let mut initial = position();
        initial["players"]["P1"]["zones"]["ex"] = json!([{"id":"burzent","card":"BP14-039"}]);
        initial["players"]["P1"]["zones"]["deck"] = json!([
            {"id":"top","card":top},{"id":"below","card":"BP01-171"}
        ]);
        let mut board = game(&initial);
        board
            .play_internal_card("burzent", PlayerId { seat: 1 })
            .unwrap_err();
        board
            .internal_rule_action(&json!({"do":"end-phase"}))
            .unwrap();
        checks(&mut board);
        let state = board.projection(View::Referee).unwrap();
        assert_eq!(state["P1"]["ex"], json!(["burzent"]));
        if top == "BP09-049" {
            assert_eq!(state["P1"]["field"], json!(["top"]));
            assert_eq!(state["P1"]["deck"], json!(["below"]));
        } else {
            assert_eq!(state["P1"]["field"].as_array().unwrap().len(), 0);
            assert!(
                state["P1"]["deck"] == json!(["top", "below"])
                    || state["P1"]["deck"] == json!(["below", "top"])
            );
        }
    }
}
