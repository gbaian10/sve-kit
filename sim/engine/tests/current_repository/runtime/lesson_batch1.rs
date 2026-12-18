use super::*;

#[test]
fn csd02a_002_lesson_behavior_and_all_printings() {
    for number in ["CSD02a-002", "CSD02a-SL02"] {
        let (game, before) = lesson::play_with_lesson(number, true, json!([]));
        let view = game.projection(View::Referee).unwrap();
        paid(&view, &before, 1, 0);
        assert_eq!(view["objects"]["enemy"]["power"], 2_u8);
        assert_eq!(view["objects"]["enemy"]["hp"], 9_u8);
    }
}
