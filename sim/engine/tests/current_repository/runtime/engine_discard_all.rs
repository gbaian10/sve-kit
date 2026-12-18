
use super::*;

fn play_and_resolve_fanfare(game: &mut Game, printing: &str) {
    assert!(matches!(
        game.play_internal_card("source", actor()).unwrap(),
        CardPlay::Entered(_)
    ), "the played card should enter before its Fanfare resolves");
    let question = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &question.domain else {
        panic!("expected the played card's Fanfare");
    };
    assert_eq!(options.len(), 1, "one printed Fanfare should be pending");
    assert_eq!(options[0].card, printing, "the pending trigger uses this printing");
    assert!(matches!(
        game.answer_internal_card(
            question.actor,
            question.token,
            Answer::Pending(options[0].handle),
        )
        .unwrap(),
        CardPlay::Resolved(_)
    ), "the selected Fanfare should resolve");
    game.resume_internal_card().unwrap();
}

#[test]
fn bp02_052_and_printed_alias_damage_by_hand_count_then_discard_the_whole_hand() {
    for printing in ["BP02-052", "BP02-SL10"] {
        let mut initial = draw_position();
        initial["players"]["P1"]["zones"]["hand"] = json!([
            {"id":"source","card":printing},
            {"id":"discard-a","card":"BP01-037"},
            {"id":"discard-b","card":"BP01-037"}
        ]);
        initial["players"]["P2"]["zones"]["field"] = json!([
            {"id":"enemy-a","card":"BP01-037"},
            {"id":"enemy-b","card":"BP01-037"}
        ]);
        let mut game = game(&initial);

        play_and_resolve_fanfare(&mut game, printing);

        let state = game.projection(View::Referee).unwrap();
        assert_eq!(state["P2"]["leader"]["life"], 18_u8, "damage equals the two-card hand");
        for enemy in ["enemy-a", "enemy-b"] {
            assert_eq!(state["objects"][enemy]["damage"], 2_u8, "each enemy follower takes hand-count damage");
        }
        assert_eq!(state["P2"]["field"], json!(["enemy-a", "enemy-b"]), "damage does not destroy by itself");
        assert_eq!(state["P2"]["cemetery"], json!([]), "enemy followers remain out of the cemetery");
        assert_eq!(state["P1"]["hand"], json!([]), "all remaining cards leave hand");
        assert_eq!(state["P1"]["cemetery"], json!(["discard-a", "discard-b"]), "the whole hand is discarded");
    }
}
