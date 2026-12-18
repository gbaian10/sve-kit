use super::*;
use sve_engine::game::internal::SearchAnswer;

const PLAYER: PlayerId = PlayerId { seat: 1 };

fn loaded(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "d03-probe",
    )
    .unwrap()
}

fn ability(number: &str, line: u32) -> AbilityId {
    selection().current[number]
        .program
        .card()
        .abilities
        .iter()
        .find(|a| a.source.line == line)
        .unwrap()
        .node
        .id
}

fn settle(game: &mut Game, mut step: Option<CardPlay>) {
    for _ in 0_u8..80_u8 {
        if let Some(CardPlay::Awaiting(q)) = step.take() {
            let answer = match &q.domain {
                InputDomain::Pending(options) => Answer::Pending(options[0].handle),
                InputDomain::Targets(d) => Answer::Targets(
                    d.members
                        .iter()
                        .take(usize::try_from(d.cardinality.maximum.unwrap_or(Nat(1)).0).unwrap())
                        .map(|m| m.handle)
                        .collect(),
                ),
                InputDomain::CostMaterials(d) => Answer::CostMaterials(
                    d.members
                        .iter()
                        .take(usize::try_from(d.cardinality.minimum.0).unwrap())
                        .map(|m| m.handle)
                        .collect(),
                ),
                InputDomain::Order(cards) => {
                    Answer::Order(cards.iter().map(|m| m.handle).collect())
                }
                InputDomain::Modes { .. } => Answer::Modes(vec![ModeId(2)]),
                InputDomain::Integer(bounds) => Answer::Integer(Nat(2
                    .min(bounds.maximum.unwrap_or(Nat(2)).0)
                    .max(bounds.minimum.0))),
                InputDomain::OptionalCost => Answer::OptionalCost(true),
                InputDomain::WardEntry { .. } => Answer::WardEntry(false),
                InputDomain::Search(d) => {
                    assert!(d.groups.is_none(), "probe expects an ungrouped search");
                    Answer::Search(SearchAnswer::Ungrouped(
                        d.cards
                            .iter()
                            .take(
                                usize::try_from(
                                    d.cardinality.maximum.unwrap_or(d.cardinality.minimum).0,
                                )
                                .unwrap(),
                            )
                            .map(|m| m.handle)
                            .collect(),
                    ))
                }
                _ => panic!("unexpected probe decision"),
            };
            step = Some(game.answer_internal_card(q.actor, q.token, answer).unwrap());
            continue;
        }
        if game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
            game.resume_internal_card().unwrap();
            continue;
        }
        let Some(q) = game.internal_pending_choice().unwrap() else {
            return;
        };
        let InputDomain::Pending(options) = &q.domain else {
            panic!("expected pending ability");
        };
        step = Some(
            game.answer_internal_card(q.actor, q.token, Answer::Pending(options[0].handle))
                .unwrap(),
        );
    }
    panic!("probe did not settle");
}

fn play(game: &mut Game) {
    let step = game.play_internal_card("source", PLAYER).unwrap();
    settle(game, Some(step));
}
fn activate(game: &mut Game, number: &str, line: u32) {
    let step = game
        .activate_internal_card("source", ability(number, line), PLAYER)
        .unwrap();
    settle(game, Some(step));
}

#[test]
fn bp04_041_fanfare_partitions_all_four_observed_cards() {
    let mut initial = source("BP04-041", "hand");
    initial["players"]["P1"]["zones"]["deck"] = json!(
        (1_u8..=4_u8)
            .map(|i| json!({"id":format!("card{i}"),"card":"BP01-171"}))
            .collect::<Vec<_>>()
    );
    let mut game = loaded(&initial);
    play(&mut game);
    let view = state(&game);
    assert_eq!(view["P1"]["hand"], json!(["card1"]));
    assert_eq!(view["P1"]["cemetery"], json!(["card2"]));
    assert_eq!(view["P1"]["deck"], json!(["card3", "card4"]));
}

#[test]
fn bp04_041_fanfare_resolves_with_fewer_than_four_deck_cards() {
    for count in 0_u8..=3_u8 {
        let mut initial = source("BP04-041", "hand");
        initial["players"]["P1"]["zones"]["deck"] = json!(
            (1_u8..=count)
                .map(|i| json!({"id":format!("card{i}"),"card":"BP01-171"}))
                .collect::<Vec<_>>()
        );
        let mut game = loaded(&initial);
        play(&mut game);
        let view = state(&game);
        assert_eq!(
            view["P1"]["hand"],
            if count >= 1 {
                json!(["card1"])
            } else {
                json!([])
            }
        );
        assert_eq!(
            view["P1"]["cemetery"],
            if count >= 2 {
                json!(["card2"])
            } else {
                json!([])
            }
        );
        assert_eq!(
            view["P1"]["deck"],
            if count >= 3 {
                json!(["card3"])
            } else {
                json!([])
            }
        );
    }
}

#[test]
fn bp11_032_declares_and_pays_x_to_create_that_many_knights() {
    let mut game = loaded(&source("BP11-032", "hand"));
    play(&mut game);
    let view = state(&game);
    assert_eq!(view["P1"]["field"].as_array().unwrap().len(), 3);
    assert_eq!(view["P1"]["pp"]["current"], 6_u8);
}

#[test]
fn bp14_066_removes_two_hot_spring_counters_before_its_buff() {
    let mut initial = source("BP14-066", "field");
    initial["players"]["P1"]["zones"]["field"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"spa","card":"BP14-059","state":{"counters":{"神湯カウンター":2_u8}}}));
    let mut game = loaded(&initial);
    let before = state(&game)["objects"]["source"]["power"].as_i64().unwrap();
    activate(&mut game, "BP14-066", 2);
    let view = state(&game);
    assert_eq!(view["objects"]["source"]["power"], before + 1);
    assert_eq!(view["objects"]["spa"]["counters"]["神湯カウンター"], 0_u8);
    assert!(
        view["objects"]["source"]["keywords"]
            .as_array()
            .unwrap()
            .contains(&json!("疾走"))
    );
    game.activate_internal_card("source", ability("BP14-066", 2), PLAYER)
        .expect_err("the printed payment or per-turn quota must reject this activation");
}
