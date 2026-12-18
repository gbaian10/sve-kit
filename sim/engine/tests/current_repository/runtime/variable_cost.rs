use super::*;

fn position(card: &str, zone: &str) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"][zone] = json!([{"id":"source","card":card}]);
    initial["players"]["P1"]["zones"]["deck"] = json!([{"id":"drawn","card":"BP01-037"}]);
    initial
}

fn from_position(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "variable-printed-cost",
    )
    .unwrap()
}

fn finish(game: &mut Game, mut result: CardPlay) {
    while let CardPlay::Awaiting(question) = result {
        let answer = match &question.domain {
            InputDomain::DeclareName(_) => panic!("unexpected card name declaration"),
            InputDomain::DiceReroll { .. } => panic!("unexpected fixture dice reroll"),
            InputDomain::Targets(domain) => {
                Answer::Targets(domain.members.iter().map(|member| member.handle).collect())
            }
            InputDomain::WardEntry { .. } => Answer::WardEntry(false),
            InputDomain::TokenCapacity { choices } => {
                assert_eq!(
                    choices.len(),
                    1,
                    "the single printed token has one complete allocation"
                );
                Answer::TokenCapacity(0)
            }
            InputDomain::Abilities(_)
            | InputDomain::ResourceEntryPayment { .. }
            | InputDomain::Quick { .. }
            | InputDomain::OptionalCost
            | InputDomain::CostMaterials(_)
            | InputDomain::BeforeDraw
            | InputDomain::Pending(_)
            | InputDomain::TriggerQuota(_)
            | InputDomain::Integer(_)
            | InputDomain::Order(_)
            | InputDomain::DamageReplacements(_)
            | InputDomain::DriveTrigger { .. }
            | InputDomain::Search(_)
            | InputDomain::SearchPartition(_)
            | InputDomain::Distribution(_)
            | InputDomain::SearchReplacement
            | InputDomain::Modes { .. } => panic!("unexpected printed card decision"),
        };
        result = game
            .answer_internal_card(question.actor, question.token, answer)
            .unwrap();
    }
    while game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
        game.resume_internal_card().unwrap();
    }
}

fn play(game: &mut Game) {
    let result = game
        .play_internal_card("source", PlayerId { seat: 1 })
        .unwrap();
    finish(game, result);
}

#[test]
fn bp19_073_keeps_its_ex_discount_draw_and_awakened_orca_count() {
    for zone in ["hand", "ex"] {
        for maximum in [6_u8, 7] {
            let mut initial = position("BP19-073", zone);
            initial["players"]["P1"]["pp"] = json!({"current":maximum,"max":maximum});
            let mut game = from_position(&initial);
            play(&mut game);
            let state = game.projection(View::Referee).unwrap();
            assert_eq!(
                state["P1"]["pp"]["current"],
                maximum - if zone == "ex" { 1 } else { 2 }
            );
            assert_eq!(state["P1"]["hand"], json!(["drawn"]));
            let field = state["P1"]["field"].as_array().unwrap();
            assert_eq!(field.len(), if maximum == 7 { 2 } else { 1 });
            for id in field {
                assert_eq!(state["objects"][id.as_str().unwrap()]["name"], "オルカ");
            }
        }
    }
}
