use super::*;
use sve_engine::game::internal::SearchAnswer;

fn position(card: &str) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":card}]);
    initial["players"]["P1"]["zones"]["deck"] = json!([{"id":"draw","card":"BP01-171"}]);
    initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"BP01-037"}]);
    initial
}
fn game(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "wire-sol-g-ready13",
    )
    .unwrap()
}
fn finish(game: &mut Game, mut play: CardPlay) {
    while let CardPlay::Awaiting(q) = play {
        let answer = match &q.domain {
            InputDomain::DeclareName(_) => panic!("unexpected card name declaration"),
            InputDomain::Targets(d) => Answer::Targets(
                d.members
                    .iter()
                    .take(
                        usize::try_from(d.cardinality.maximum.unwrap_or(d.cardinality.minimum).0)
                            .unwrap(),
                    )
                    .map(|m| m.handle)
                    .collect(),
            ),
            InputDomain::CostMaterials(d) => Answer::CostMaterials(
                d.members
                    .iter()
                    .take(
                        usize::try_from(d.cardinality.maximum.unwrap_or(d.cardinality.minimum).0)
                            .unwrap(),
                    )
                    .map(|m| m.handle)
                    .collect(),
            ),
            InputDomain::Search(d) => Answer::Search(SearchAnswer::Ungrouped(
                d.cards
                    .iter()
                    .take(
                        usize::try_from(d.cardinality.maximum.unwrap_or(d.cardinality.minimum).0)
                            .unwrap(),
                    )
                    .map(|m| m.handle)
                    .collect(),
            )),
            InputDomain::Order(d) => Answer::Order(d.iter().map(|m| m.handle).collect()),
            InputDomain::WardEntry { .. } => Answer::WardEntry(false),
            InputDomain::OptionalCost => Answer::OptionalCost(true),
            InputDomain::DiceReroll { .. } => panic!("unexpected dice decision"),
            InputDomain::Abilities(_)
            | InputDomain::ResourceEntryPayment { .. }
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
            | InputDomain::Modes { .. }
            | InputDomain::TokenCapacity { .. } => panic!("Unexpected card decision"),
        };
        play = game.answer_internal_card(q.actor, q.token, answer).unwrap();
    }
}
fn settle(game: &mut Game) {
    loop {
        if game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
            game.resume_internal_card().unwrap();
        }
        let Some(q) = game.internal_pending_choice().unwrap() else {
            break;
        };
        let InputDomain::Pending(options) = &q.domain else {
            panic!("Expected a pending ability")
        };
        let play = game
            .answer_internal_card(q.actor, q.token, Answer::Pending(options[0].handle))
            .unwrap();
        finish(game, play);
    }
}
fn play(game: &mut Game, id: &str) {
    let step = game.play_internal_card(id, actor()).unwrap();
    finish(game, step);
    settle(game);
}
fn activation(card: &str) -> AbilityId {
    selection().current[card]
        .program
        .card()
        .abilities
        .iter()
        .find(|a| {
            a.node.kind == AbilityKind::Activated
                && matches!(a.node.source.origin, AbilityOrigin::Printed { .. })
        })
        .unwrap()
        .node
        .id
}

/// KE-14: only an Onmyoji follower or a spell can be taken; an amulet (BP21-P21 is an
/// Alchemist amulet) and an ordinary follower among the looked-at cards are never offered.
/// No printed Onmyoji amulet exists; the conditions unit tests cover that combination.
#[test]
fn bp20_054_discards_then_finds_a_spell_and_counts_union_for_shikigami() {
    for card in ["BP20-054", "BP20-P28"] {
        for mixed in [false, true] {
            for count in [6_u8, 7] {
                let mut initial = position(card);
                initial["players"]["P1"]["zones"]["hand"] =
                    json!([{"id":"source","card":card},{"id":"discard","card":"BP01-171"}]);
                initial["players"]["P1"]["zones"]["deck"] =
                    json!([{"id":"spell","card":"BP06-042"},{"id":"other","card":"BP01-171"}]);
                initial["players"]["P1"]["zones"]["cemetery"] = json!(
                    (0..count)
                        .map(|i| {
                            let material = if mixed {
                                if i % 2 == 0 { "BP06-039" } else { "BP01-100" }
                            } else {
                                "BP06-042"
                            };
                            json!({"id":format!("material-{i}"),"card":material})
                        })
                        .collect::<Vec<_>>()
                );
                let mut board = game(&initial);
                play(&mut board, "source");
                assert_eq!(
                    board.projection(View::Referee).unwrap()["P1"]["hand"],
                    json!(["spell"])
                );
                let opponent = board.projection(View::P2).unwrap();
                let known = opponent["known_cards"].as_array().unwrap();
                assert!(known.iter().any(|item| item["id"] == "spell"));
                assert!(!known.iter().any(|item| item["id"] == "other"));
                let result = board.activate_internal_card("source", activation(card), actor());
                if count == 6 {
                    assert!(result.is_err());
                } else {
                    finish(&mut board, result.unwrap());
                    settle(&mut board);
                }
                let state = board.projection(View::Referee).unwrap();
                let field = state["P1"]["field"].as_array().unwrap();
                assert_eq!(field.len(), if count == 6 { 1 } else { 2 });
                if count == 7 {
                    let token = field
                        .iter()
                        .find(|id| id.as_str() != Some("source"))
                        .unwrap()
                        .as_str()
                        .unwrap();
                    assert_eq!(state["objects"][token]["card"], "BP06-T02");
                }
            }
        }
    }
}
