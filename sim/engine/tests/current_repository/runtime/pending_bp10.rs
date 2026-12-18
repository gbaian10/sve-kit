use super::*;
use sve_engine::game::internal::SearchAnswer;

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

fn activate(game: &mut Game, card: &str, index: usize) {
    let step = game
        .activate_internal_card("source", printed_activation(card, index), actor())
        .unwrap();
    finish_with(game, step, &[1]);
    triggers_with(game, &[1]);
}

fn attack(game: &mut Game, attacker: &str, target: &str) {
    assert_eq!(
        game.internal_rule_action(&json!({"do":"attack","attacker":attacker,"target":target}))
            .unwrap()
            .outcome,
        "resolved",
        "the attack is declared"
    );
    loop {
        triggers_with(game, &[1]);
        let Some(question) = game.internal_quick_choice().unwrap() else {
            break;
        };
        let step = game
            .answer_internal_card(question.actor, question.token, Answer::Quick(None))
            .unwrap();
        finish_with(game, step, &[1]);
    }
}

#[test]
fn bp10_011_puts_a_seen_card_in_ex_then_deals_damage_per_distinct_ex_cost() {
    let mut initial = in_hand("BP10-011");
    initial["players"]["P1"]["zones"]["deck"] = json!([
        {"id":"sage","card":"BP01-037"},{"id":"goblin","card":"BP01-171"},
        {"id":"other","card":"BP01-171"}
    ]);
    initial["players"]["P1"]["zones"]["ex"] = json!([{"id":"held","card":"BP01-171"}]);
    let mut game = game(&initial);
    play(&mut game);
    let entered = game.projection(View::Referee).unwrap();
    assert_eq!(entered["P1"]["ex"], json!(["held", "sage"]));
    assert_eq!(entered["P1"]["deck"], json!(["goblin", "other"]));
    activate(&mut game, "BP10-011", 0);
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(
        state["objects"]["enemy"]["damage"], 2_u8,
        "costs one and five are two kinds"
    );
}

#[test]
fn bp10_031_mills_two_and_evolves_when_the_opponent_reaches_ten() {
    let mut initial = in_hand("BP10-031");
    initial["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"form","card":"BP10-032"}]);
    initial["players"]["P2"]["zones"]["deck"] = json!(cards("theirs", "BP01-171", 2));
    initial["players"]["P2"]["zones"]["cemetery"] = json!(cards("grave", "BP01-171", 8));
    let mut game = game(&initial);
    play(&mut game);
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(state["P2"]["cemetery"].as_array().unwrap().len(), 10);
    assert_eq!(state["P1"]["evolve_deck"], json!([]));
}

#[test]
fn bp10_080_crimson_fanfare_then_attack_damage_equals_power() {
    let mut initial = in_hand("BP10-080");
    push(
        &mut initial,
        "hand",
        vec![json!({"id":"payer","card":"BP01-118"})],
    );
    let mut game = game(&initial);
    // The payer pings every leader, so our life decreased this turn.
    play_with(&mut game, "payer", &[1]);
    play(&mut game);
    let entered = game.projection(View::Referee).unwrap();
    assert_eq!(entered["objects"]["source"]["power"], 3_u8);
    assert!(has_keyword(&entered, "source", "突進"));
    attack(&mut game, "source", "enemy");
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(state["P2"]["leader"]["life"], 16_u8, "one from the payer, three from the attack");
    assert_eq!(state["P2"]["cemetery"], json!(["enemy"]), "bane destroys");
}
