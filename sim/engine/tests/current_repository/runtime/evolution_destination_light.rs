use super::*;
use sve_engine::game::internal::SearchAnswer;

fn game(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "evolution-destination-light",
    )
    .unwrap()
}

fn count(cardinality: &Cardinality, available: usize) -> usize {
    cardinality
        .maximum
        .map_or(available, |n| usize::try_from(n.0).unwrap())
        .min(available)
}

fn answer(domain: &InputDomain) -> Answer {
    match domain {
        InputDomain::DeclareName(_) => panic!("unexpected card name declaration"),
        InputDomain::DiceReroll { .. } => panic!("unexpected fixture dice reroll"),
        InputDomain::Targets(d) => Answer::Targets(
            d.members
                .iter()
                .take(count(&d.cardinality, d.members.len()))
                .map(|m| m.handle)
                .collect(),
        ),
        InputDomain::CostMaterials(d) => Answer::CostMaterials(
            d.members
                .iter()
                .take(count(&d.cardinality, d.members.len()))
                .map(|m| m.handle)
                .collect(),
        ),
        InputDomain::Search(d) => Answer::Search(SearchAnswer::Ungrouped(
            d.cards
                .iter()
                .take(count(&d.cardinality, d.cards.len()))
                .map(|m| m.handle)
                .collect(),
        )),
        InputDomain::Order(cards) => Answer::Order(cards.iter().map(|m| m.handle).collect()),
        InputDomain::WardEntry { .. } => Answer::WardEntry(false),
        InputDomain::OptionalCost => Answer::OptionalCost(true),
        InputDomain::ResourceEntryPayment { .. }
        | InputDomain::Quick { .. }
        | InputDomain::BeforeDraw
        | InputDomain::Pending(_)
        | InputDomain::TriggerQuota(_)
        | InputDomain::Integer(_)
        | InputDomain::DamageReplacements(_)
        | InputDomain::DriveTrigger { .. }
        | InputDomain::SearchPartition(_)
        | InputDomain::Distribution(_)
        | InputDomain::SearchReplacement
        | InputDomain::TokenCapacity { .. }
        | InputDomain::Abilities(_)
        | InputDomain::Modes { .. } => panic!("unexpected printed choice: {domain:?}"),
    }
}

fn finish(game: &mut Game, mut play: CardPlay) {
    loop {
        while let CardPlay::Awaiting(question) = play {
            let response = answer(&question.domain);
            play = game
                .answer_internal_card(question.actor, question.token, response)
                .unwrap();
        }
        if game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
            game.resume_internal_card().unwrap();
        }
        let Some(question) = game.internal_pending_choice().unwrap() else {
            break;
        };
        let InputDomain::Pending(options) = &question.domain else {
            panic!("printed pending ability");
        };
        assert!(
            !options.is_empty(),
            "a pending question offers an occurrence"
        );
        play = game
            .answer_internal_card(
                question.actor,
                question.token,
                Answer::Pending(options[0].handle),
            )
            .unwrap();
    }
}

#[test]
fn ceryneia_fanfare_reveals_an_amulet_and_keeps_the_other_cards_on_bottom() {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":"BP09-089"}]);
    initial["players"]["P1"]["zones"]["deck"] = json!([
        {"id":"other","card":"BP01-171"},{"id":"found","card":"BP13-087"},
        {"id":"spare","card":"BP13-087"},{"id":"fourth","card":"BP01-171"},
        {"id":"fifth","card":"BP01-171"},{"id":"unseen","card":"BP13-087"}]);
    let mut board = game(&initial);
    let play = board
        .play_internal_card("source", PlayerId { seat: 1 })
        .unwrap();
    finish(&mut board, play);
    let state = board.projection(View::Referee).unwrap();
    assert_eq!(state["P1"]["hand"], json!(["found"]));
    assert_eq!(
        state["P1"]["deck"],
        json!(["unseen", "other", "spare", "fourth", "fifth"])
    );
    let opponent = board.projection(View::P2).unwrap();
    assert!(
        opponent["known_cards"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["id"] == "found"),
        "the selected amulet is revealed"
    );
}
