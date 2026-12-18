use super::*;
use sve_engine::game::internal::SearchAnswer;

fn position(card: &str, zone: &str) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["leader"]["life"] = json!(10_u8);
    initial["players"]["P1"]["zones"][zone] = json!([{"id":"source","card":card}]);
    initial["players"]["P1"]["zones"]["evolve_deck"] = json!([
        {"id":"carrot0","card":"CSD01-032"},
        {"id":"carrot1","card":"CSD01-032"},
        {"id":"carrot2","card":"CSD01-032"}
    ]);
    initial["players"]["P1"]["zones"]["deck"] = json!(
        (0_u8..8_u8)
            .map(|i| json!({"id":format!("draw{i}"),"card":"BP01-171"}))
            .collect::<Vec<_>>()
    );
    initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"BP04-117","state":{"hp":20_u8,"max_hp":20_u8,"power":0_u8,"acted":true}}]);
    initial
}
fn from_position(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "meal-cards",
    )
    .unwrap()
}
fn finish(game: &mut Game, play: CardPlay) {
    finish_with_cost(game, play, true);
}
fn finish_with_cost(game: &mut Game, mut play: CardPlay, pay_cost: bool) {
    while let CardPlay::Awaiting(question) = play {
        let answer = match &question.domain {
            InputDomain::DeclareName(_) => panic!("unexpected card name declaration"),
            InputDomain::DiceReroll { .. } => panic!("unexpected fixture dice reroll"),
            InputDomain::WardEntry { .. } => Answer::WardEntry(false),
            InputDomain::OptionalCost => Answer::OptionalCost(pay_cost),
            InputDomain::CostMaterials(domain) => Answer::CostMaterials(
                domain
                    .members
                    .iter()
                    .take(usize::try_from(domain.cardinality.minimum.0).unwrap())
                    .map(|m| m.handle)
                    .collect(),
            ),
            InputDomain::Targets(domain) => Answer::Targets(
                domain
                    .members
                    .iter()
                    .find(|m| m.card.is_some())
                    .or_else(|| domain.members.first())
                    .map(|m| vec![m.handle])
                    .unwrap_or_default(),
            ),
            InputDomain::Search(domain) => Answer::Search(SearchAnswer::Ungrouped(
                domain
                    .cards
                    .first()
                    .map(|c| vec![c.handle])
                    .unwrap_or_default(),
            )),
            InputDomain::Order(cards) => Answer::Order(cards.iter().map(|c| c.handle).collect()),
            InputDomain::Quick { .. } => Answer::Quick(None),
            InputDomain::DriveTrigger { .. }
            | InputDomain::TokenCapacity { .. }
            | InputDomain::Abilities(_)
            | InputDomain::ResourceEntryPayment { .. }
            | InputDomain::BeforeDraw
            | InputDomain::Pending(_)
            | InputDomain::DamageReplacements(_)
            | InputDomain::TriggerQuota(_)
            | InputDomain::Integer(_)
            | InputDomain::SearchPartition(_)
            | InputDomain::Distribution(_)
            | InputDomain::SearchReplacement
            | InputDomain::Modes { .. } => {
                panic!("unexpected printed choice: {:?}", question.domain)
            }
        };
        play = game
            .answer_internal_card(question.actor, question.token, answer)
            .unwrap();
    }
    assert!(
        matches!(
            play,
            CardPlay::Resolved(_) | CardPlay::Entered(_) | CardPlay::Cancelled
        ),
        "a printed procedure must resolve, enter, or cancel an unpayable or declined ability"
    );
}
fn settle(game: &mut Game) {
    settle_with_cost(game, true);
}
fn settle_with_cost(game: &mut Game, pay_cost: bool) {
    loop {
        if game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
            game.resume_internal_card().unwrap();
        }
        let Some(question) = game.internal_pending_choice().unwrap() else {
            break;
        };
        let InputDomain::Pending(options) = &question.domain else {
            panic!("printed pending");
        };
        let play = game
            .answer_internal_card(
                question.actor,
                question.token,
                Answer::Pending(options[0].handle),
            )
            .unwrap();
        finish_with_cost(game, play, pay_cost);
    }
}
fn play(game: &mut Game, holder: &str) {
    let entered = game
        .play_internal_card(holder, PlayerId { seat: 1 })
        .unwrap();
    finish(game, entered);
    settle(game);
}

#[test]
fn ecp01_024_unrelated_uma_does_not_reduce_the_three_pp_cost() {
    let mut initial = position("ECP01-024", "hand");
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"uma","card":"CP01-022"}]);
    let mut game = from_position(&initial);
    play(&mut game, "source");
    assert_eq!(
        game.projection(View::Referee).unwrap()["P1"]["pp"]["current"],
        7_u8
    );
}
