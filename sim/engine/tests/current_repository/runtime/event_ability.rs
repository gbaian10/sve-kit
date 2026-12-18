use super::union_burst_batch1::{build, enter, finish, pending, position, ub};
use super::*;

fn settle(game: &mut Game) {
    while game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
        game.resume_internal_card().unwrap();
    }
}
fn activate(game: &mut Game, source: &str, card: &str) -> CardPlay {
    let definition = selection().current[card]
        .program
        .card()
        .abilities
        .iter()
        .find(|ability| ability.node.kind == AbilityKind::Activated)
        .unwrap()
        .node
        .id;
    game.activate_internal_card(source, definition, PlayerId { seat: 1 })
        .unwrap()
}
fn trigger(game: &mut Game, card: &str) {
    let play = pending(game, card);
    assert!(
        matches!(finish(game, play), CardPlay::Resolved(_)),
        "the printed observer resolves"
    );
    settle(game);
}
#[test]
fn mitsuki_and_ninon_observe_each_others_ub_but_not_their_own() {
    for card in aliases("CP04-033") {
        let mut initial = position(&card, "hand");
        initial["players"]["P1"]["zones"]["field"] = json!([{"id":"ninon","card":"CP04-035"}]);
        let mut game = build(&initial);
        enter(&mut game);
        let fanfare = pending(&mut game, &card);
        ub(&resolved(finish(&mut game, fanfare)));
        trigger(&mut game, "CP04-035");
        let after_fanfare = game.projection(View::Referee).unwrap();
        assert_eq!(
            after_fanfare["objects"]["enemy"]["power"], 8_u8,
            "Mitsuki's own UB excludes her observer"
        );
        assert_eq!(after_fanfare["objects"]["ninon"]["power"], 3_u8);
        let ninon_ub = activate(&mut game, "ninon", "CP04-035");
        ub(&resolved(finish(&mut game, ninon_ub)));
        trigger(&mut game, &card);
        let state = game.projection(View::Referee).unwrap();
        assert_eq!(state["objects"]["enemy"]["power"], 7_u8);
        assert_eq!(state["objects"]["enemy"]["hp"], 12_u8);
        assert_eq!(
            state["objects"]["ninon"]["power"], 3_u8,
            "Ninon's own UB does not buff her again"
        );
        assert_eq!(state["objects"]["ninon"]["acted"], false);
        assert!(game.internal_pending_choice().unwrap().is_none());
    }
}
