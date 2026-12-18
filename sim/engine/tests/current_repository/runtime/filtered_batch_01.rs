use super::*;

#[test]
fn filtered_batch_01_bp05_011_checks_printed_effect() {
    for card in ["BP05-011", "BP05-P06"] {
        for count in [2, 3] {
            let mut game = game(&cemetery_filter_position(card, "BP01-006", count, false));
            let play = game
                .play_internal_card("source", PlayerId { seat: 1 })
                .unwrap();
            finish_filtered_play(&mut game, play);
            let state = game.projection(View::Referee).unwrap();
            assert_eq!(
                state["P1"]["hand"].as_array().unwrap().len(),
                usize::from(count >= 3)
            );
            assert_eq!(state["objects"]["enemy"]["damage"], 7_u8);
        }
    }
}
