use super::*;
use sve_engine::game::internal::SearchAnswer;

fn finish_mode(game: &mut Game, mut play: CardPlay, mode: u64) {
    while let CardPlay::Awaiting(question) = play {
        let answer = if matches!(&question.domain, InputDomain::WardEntry { .. }) {
            Answer::WardEntry(false)
        } else if matches!(&question.domain, InputDomain::OptionalCost) {
            Answer::OptionalCost(true)
        } else if let InputDomain::CostMaterials(domain) = &question.domain {
            Answer::CostMaterials(
                domain
                    .members
                    .iter()
                    .take(usize::try_from(domain.cardinality.minimum.0).unwrap())
                    .map(|m| m.handle)
                    .collect(),
            )
        } else if let InputDomain::Search(domain) = &question.domain {
            Answer::Search(SearchAnswer::Ungrouped(
                domain
                    .cards
                    .iter()
                    .find(|card| card.card == "BP01-016")
                    .or_else(|| domain.cards.last())
                    .into_iter()
                    .map(|c| c.handle)
                    .collect(),
            ))
        } else if matches!(&question.domain, InputDomain::Modes { .. }) {
            Answer::Modes(vec![ModeId(mode)])
        } else {
            let InputDomain::Targets(domain) = &question.domain else {
                panic!("unexpected printed choice: {:?}", question.domain);
            };
            Answer::Targets(
                domain
                    .members
                    .iter()
                    .take(
                        domain
                            .cardinality
                            .maximum
                            .map_or(1_usize, |n| usize::try_from(n.0).unwrap()),
                    )
                    .map(|m| m.handle)
                    .collect(),
            )
        };
        play = game
            .answer_internal_card(question.actor, question.token, answer)
            .unwrap();
    }
    assert!(
        !matches!(play, CardPlay::Cancelled),
        "the printed play has legal targets and payment"
    );
}

fn trigger_mode(game: &mut Game, mode: u64) {
    let question = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &question.domain else {
        panic!("pending trigger")
    };
    assert!(!options.is_empty(), "a printed trigger is pending");
    let play = game
        .answer_internal_card(
            question.actor,
            question.token,
            Answer::Pending(options[0].handle),
        )
        .unwrap();
    finish_mode(game, play, mode);
}

fn finish(game: &mut Game, play: CardPlay) {
    finish_mode(game, play, 1);
}
fn play_and_trigger(game: &mut Game, mode: u64) {
    let play = game
        .play_internal_card("source", PlayerId { seat: 1 })
        .unwrap();
    finish(game, play);
    trigger_mode(game, mode);
}
fn batch_game(initial: &Value) -> Game {
    use std::sync::OnceLock;
    static SELECTED: OnceLock<SelectedEffects> = OnceLock::new();
    let selected = SELECTED.get_or_init(|| {
        let (mut snapshot, keywords, mut input) = inputs().clone();
        let mut face = snapshot.lines().map(|line| serde_json::from_str::<Value>(line).unwrap())
            .find(|card| card["number"] == "BP01-037").unwrap()["faces"][0].clone();
        face["name"] = json!("counter-fairy");
        face["card_type"] = json!("フォロワー");
        face["card_class"] = json!("ニュートラル");
        face["traits"] = json!(["妖精"]);
        face["text"] = Value::Null;
        face["sections"] = json!([]);
        face["cost"] = json!("1");
        face["power"] = json!("1");
        face["hp"] = json!("3");
        snapshot.push_str(&json!({"number":"count-fairy","faces":[face]}).to_string());
        snapshot.push('\n');
        input["documents"].as_array_mut().unwrap().push(json!([
            "count-fairy.yaml",
            "format: 1\nkind: fixture_cards\ncards:\n  count-fairy:\n    status: complete\n"
        ]));
        repository::select(&snapshot, &keywords, &input).unwrap()
    });
    let mut game = Game::from_selected_effects(
        selected.clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "ex-fairy-material",
    )
    .unwrap();
    game.load_internal_card(
        "count-fairy",
        &WellFormedCardProgram::check(CardProgram {
            abilities: vec![],
            card_play_costs: vec![],
        })
        .unwrap(),
    )
    .unwrap();
    game
}

#[test]
fn ex_batch_02_bp22_011_checks_printed_effect() {
    for card in ["BP22-011", "PR-609"] {
        for count in [3_usize, 4] {
            let mut game = batch_game(&ex_filter_position(card, "BP01-T03", count));
            play_and_trigger(&mut game, 1);
            let state = game.projection(View::Referee).unwrap();
            assert_eq!(state["P1"]["ex"].as_array().unwrap().len(), count + 1);
            assert_eq!(
                state["P1"]["leader"]["life"],
                10_u64 + u64::from(count == 4)
            );
            assert_eq!(
                state["P1"]["hand"].as_array().unwrap().len(),
                usize::from(count == 4)
            );
        }
    }
}
