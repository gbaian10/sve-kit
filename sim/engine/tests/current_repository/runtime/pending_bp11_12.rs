use super::*;
use sve_engine::game::internal::SearchAnswer;

fn on_field(card: &str) -> Value {
    let mut initial = in_hand(card);
    initial["players"]["P1"]["zones"]["hand"] = json!([]);
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"source","card":card}]);
    initial
}

fn push(initial: &mut Value, zone: &str, extra: Vec<Value>) {
    let slot = &mut initial["players"]["P1"]["zones"][zone];
    if slot.is_null() {
        *slot = json!([]);
    }
    slot.as_array_mut().unwrap().extend(extra);
}

fn finish_with(game: &mut Game, mut play: CardPlay, modes: &[u64]) {
    while let CardPlay::Awaiting(question) = play {
        let answer = match &question.domain {
            InputDomain::WardEntry { .. } => Answer::WardEntry(false),
            InputDomain::OptionalCost => Answer::OptionalCost(true),
            InputDomain::Modes { .. } => Answer::Modes(modes.iter().copied().map(ModeId).collect()),
            InputDomain::Search(domain) => Answer::Search(SearchAnswer::Ungrouped(
                domain
                    .cards
                    .iter()
                    .take(take(&domain.cardinality, domain.cards.len()))
                    .map(|card| card.handle)
                    .collect(),
            )),
            InputDomain::Order(cards) => {
                Answer::Order(cards.iter().map(|card| card.handle).collect())
            }
            InputDomain::TokenCapacity { choices } => {
                let chosen = choices
                    .iter()
                    .position(|names| {
                        matches!(names.as_slice(), [name] if name == "魔導装甲車" || name == "リペアモード")
                    })
                    .unwrap();
                Answer::TokenCapacity(u64::try_from(chosen).unwrap())
            }
            InputDomain::Targets(domain) => Answer::Targets(
                domain
                    .members
                    .iter()
                    .take(take(&domain.cardinality, domain.members.len()).max(1))
                    .map(|member| member.handle)
                    .collect(),
            ),
            InputDomain::CostMaterials(domain) => Answer::CostMaterials(
                domain
                    .members
                    .iter()
                    .take(take(&domain.cardinality, domain.members.len()))
                    .map(|member| member.handle)
                    .collect(),
            ),
            other => panic!("unexpected decision: {other:?}"),
        };
        play = game
            .answer_internal_card(question.actor, question.token, answer)
            .unwrap();
    }
}

fn triggers_with(game: &mut Game, modes: &[u64]) {
    loop {
        if game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
            game.resume_internal_card().unwrap();
        }
        let Some(question) = game.internal_pending_choice().unwrap() else {
            break;
        };
        let InputDomain::Pending(options) = &question.domain else {
            panic!("pending ability expected")
        };
        let step = game
            .answer_internal_card(
                question.actor,
                question.token,
                Answer::Pending(options[0].handle),
            )
            .unwrap();
        finish_with(game, step, modes);
    }
}

fn play_with(game: &mut Game, id: &str, modes: &[u64]) {
    let step = game.play_internal_card(id, actor()).unwrap();
    finish_with(game, step, modes);
    triggers_with(game, modes);
}

fn play(game: &mut Game) {
    play_with(game, "source", &[1]);
}

fn evolve(game: &mut Game) {
    assert_eq!(
        game.internal_rule_action(
            &json!({"do":"evolve","source":"source","evolve_card":"form","pay":{"pp":1_u8}})
        )
        .unwrap()
        .outcome,
        "resolved",
        "the base pays its printed evolution cost"
    );
    triggers_with(game, &[1]);
}

fn named(state: &Value, zone: &Value, name: &str) -> Vec<String> {
    zone.as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_str().unwrap().to_owned())
        .filter(|id| state["objects"][id]["name"] == name)
        .collect()
}

const HORSE: &str = "BP11-P31";

#[test]
fn bp11_006_chooses_the_armored_car_for_the_last_ex_slot_then_counts_vehicles() {
    let mut initial = in_hand("BP11-006");
    initial["players"]["P1"]["zones"]["ex"] = json!([
        {"id":"horse1","card":HORSE},{"id":"horse2","card":HORSE},
        {"id":"horse3","card":HORSE},{"id":"other","card":"BP01-171"}
    ]);
    let mut game = game(&initial);
    play(&mut game);
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(state["P1"]["ex"].as_array().unwrap().len(), 5);
    assert_eq!(named(&state, &state["P1"]["ex"], "魔導装甲車").len(), 1);
    assert_eq!(named(&state, &state["P1"]["ex"], "機動二輪車").len(), 0);
    assert_eq!(state["P2"]["leader"]["life"], 16_u8);
    assert_eq!(state["objects"]["enemy"]["damage"], 4_u8);
}

#[test]
fn bp11_048_fanfare_horse_triggers_a_draw_and_discard_once() {
    let mut game = game(&in_hand("BP11-048"));
    play(&mut game);
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(named(&state, &state["P1"]["field"], "従順な駿馬").len(), 1);
    assert_eq!(state["P1"]["hand"].as_array().unwrap().len(), 0);
    assert_eq!(state["P1"]["cemetery"].as_array().unwrap().len(), 1);
    assert_eq!(state["P1"]["deck"], json!(["second", "third"]));
}

#[test]
fn bp11_072_evolves_for_one_only_while_crimson() {
    let evolutions: Vec<u64> = selection().current["BP11-072"]
        .program
        .card()
        .abilities
        .iter()
        .filter(|a| {
            matches!(
                a.node.source.origin,
                AbilityOrigin::Keyword {
                    keyword: KeywordId::Evolution,
                    ..
                }
            )
        })
        .map(|a| a.node.id.0)
        .collect();
    let [_, crimson] = evolutions.as_slice() else {
        panic!("two printed evolutions")
    };
    let cheap = json!({"do":"evolve","source":"source","evolve_card":"form","definition":crimson,"pay":{"pp":1_u8}});
    let mut initial = on_field("BP11-072");
    initial["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"form","card":"BP11-073"}]);
    let mut calm = game(&initial);
    assert_eq!(
        calm.internal_rule_action(&cheap).unwrap().outcome,
        "cannot-evolve",
        "the one-cost evolution needs crimson"
    );
    push(
        &mut initial,
        "hand",
        vec![json!({"id":"payer","card":"BP01-118"})],
    );
    let mut game = game(&initial);
    play_with(&mut game, "payer", &[1]);
    assert_eq!(
        game.internal_rule_action(&cheap).unwrap().outcome,
        "resolved"
    );
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(state["P1"]["evolve_deck"], json!([]));
    assert_eq!(
        state["P1"]["pp"]["current"], 8_u8,
        "one for the payer, one to evolve"
    );
}

const TREE: &str = "BP07-T03";

#[test]
fn bp12_019_evolution_recovers_five_pp_with_five_nature_cards() {
    let mut initial = on_field("BP12-018");
    initial["players"]["P1"]["pp"]["current"] = json!(1_u8);
    initial["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"form","card":"BP12-019"}]);
    push(&mut initial, "field", cards("tree", TREE, 3));
    initial["players"]["P1"]["zones"]["ex"] = json!(cards("held", TREE, 1));
    let mut game = game(&initial);
    evolve(&mut game);
    assert_eq!(
        game.projection(View::Referee).unwrap()["P1"]["pp"]["current"],
        5_u8,
        "itself, three field trees and one EX tree are five nature cards"
    );
}

#[test]
fn bp12_038_costs_less_per_distinct_cemetery_cost() {
    let mut initial = in_hand("BP12-038");
    initial["players"]["P1"]["zones"]["cemetery"] = json!([
        {"id":"one","card":"BP01-171"},{"id":"five","card":"BP01-037"},
        {"id":"two","card":"BP07-044"},{"id":"three","card":"BP02-042"},{"id":"dup","card":"BP01-171"}
    ]);
    let mut game = game(&initial);
    play(&mut game);
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(state["P1"]["field"], json!(["source"]));
    assert_eq!(
        state["P1"]["pp"]["current"], 0_u8,
        "fourteen minus four kinds"
    );
}
