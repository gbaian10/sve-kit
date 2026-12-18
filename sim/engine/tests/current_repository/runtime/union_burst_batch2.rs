use super::*;

pub(super) fn end(game: &mut Game) {
    if game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
        game.resume_internal_card().unwrap();
    }
    while let Some(attack_window) = game.internal_quick_choice().unwrap() {
        game.answer_internal_card(
            attack_window.actor,
            attack_window.token,
            Answer::Quick(None),
        )
        .unwrap();
    }
    game.internal_rule_action(&json!({"do":"end-phase"}))
        .unwrap();
    let window = game.internal_quick_choice().unwrap().unwrap();
    game.answer_internal_card(window.actor, window.token, Answer::Quick(None))
        .unwrap();
}
