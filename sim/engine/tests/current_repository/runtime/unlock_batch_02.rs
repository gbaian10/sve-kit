use super::*;

fn game(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "unlock-batch-02",
    )
    .unwrap()
}

fn on_field(card: &str) -> Value {
    let mut initial = in_hand(card);
    initial["players"]["P1"]["zones"]["hand"] = json!([]);
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"source","card":card}]);
    initial
}

fn evolving(base: &str, form: &str) -> Value {
    let mut initial = on_field(base);
    initial["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"form","card":form}]);
    initial
}

fn finish_with(game: &mut Game, mut play: CardPlay, modes: &[u64]) -> CardPlay {
    while let CardPlay::Awaiting(question) = play {
        let answer = match &question.domain {
            InputDomain::WardEntry { .. } => Answer::WardEntry(false),
            InputDomain::OptionalCost => Answer::OptionalCost(true),
            InputDomain::Modes { .. } => Answer::Modes(modes.iter().copied().map(ModeId).collect()),
            InputDomain::Search(domain) => Answer::Search(search(domain)),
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
    play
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

fn named(state: &Value, zone: &Value, name: &str) -> usize {
    zone.as_array()
        .unwrap()
        .iter()
        .filter(|id| state["objects"][id.as_str().unwrap()]["name"] == name)
        .count()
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

/// The opposing ability-destroy spell is aimed at `source` controlled by P2.
fn hunted(card: &str) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"hunt","card":"BP21-072"}]);
    initial["players"]["P1"]["zones"]["deck"] = json!([{"id":"draw","card":"BP01-171"}]);
    initial["players"]["P2"]["zones"]["field"] = json!([{"id":"source","card":card}]);
    initial
}

#[test]
fn cp04_097_damages_the_opposing_leader_for_its_own_and_another_ub() {
    let mut initial = titled(in_hand("CP04-097"));
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"ninon","card":"CP04-035"}]);
    let mut game = game(&initial);
    play(&mut game);
    assert_eq!(game.projection(View::Referee).unwrap()["P2"]["leader"]["life"], 19_u8);
    let step = game
        .activate_internal_card("ninon", definition("CP04-035", AbilityKind::Activated, 0), actor())
        .unwrap();
    finish_with(&mut game, step, &[1]);
    triggers_with(&mut game, &[1]);
    assert_eq!(game.projection(View::Referee).unwrap()["P2"]["leader"]["life"], 18_u8);
}

#[test]
fn bp19_057_survives_ability_destruction_and_goes_to_ex_after_combat() {
    let mut game = game(&hunted("BP19-057"));
    play_with(&mut game, "hunt", &[1]);
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(state["P2"]["field"], json!(["source"]), "ability destruction is ignored");
    let mut initial = on_field("BP19-057");
    initial["players"]["P2"]["zones"]["field"] =
        json!([{"id":"enemy","card":"BP01-037","state":{"acted":true}}]);
    let mut board = super::game(&initial);
    attack(&mut board, "source", "enemy");
    let after = board.projection(View::Referee).unwrap();
    assert_eq!(after["P1"]["ex"].as_array().unwrap().len(), 1, "the lastword moves it to EX");
    assert_eq!(named(&after, &after["P1"]["ex"], "禁牙の執行者・ドラズエル"), 1);
}

#[test]
fn bp06_023_destroys_a_cheap_target_and_banishes_an_expensive_one() {
    for (enemy, zone) in [("BP01-037", "cemetery"), ("BP14-032", "banish")] {
        let mut initial = evolving("BP06-022", "BP06-023");
        initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":enemy}]);
        let mut game = game(&initial);
        evolve(&mut game);
        assert_eq!(
            game.projection(View::Referee).unwrap()["P2"][zone],
            json!(["enemy"]),
            "{enemy}"
        );
    }
}
