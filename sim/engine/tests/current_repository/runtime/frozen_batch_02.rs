use super::*;

fn batch_selection() -> &'static SelectedEffects {
    static SELECTED: OnceLock<SelectedEffects> = OnceLock::new();
    SELECTED.get_or_init(|| {
        let (mut snapshot, keywords, mut input) = inputs().clone();
        let mut face = snapshot.lines().map(|line| serde_json::from_str::<Value>(line).unwrap())
            .find(|entry| entry["number"] == "BP01-037").unwrap()["faces"][0].clone();
        face["name"] = json!("frozen counterexample opponent");
        face["text"] = Value::Null;
        face["sections"] = json!([]);
        face["power"] = json!("10");
        face["hp"] = json!("20");
        snapshot.push_str(&json!({"number":"frozen-foe","faces":[face]}).to_string());
        snapshot.push('\n');
        input["documents"].as_array_mut().unwrap().push(json!([
            "frozen-foe.yaml",
            "format: 1\nkind: fixture_cards\ncards:\n  frozen-foe:\n    status: complete\n"
        ]));
        repository::select(&snapshot, &keywords, &input).unwrap()
    })
}

fn batch_game(value: &Value) -> Game {
    let mut game = Game::from_selected_effects(
        batch_selection().clone(),
        value,
        &Value::Null,
        &Value::Null,
        "frozen-batch",
    )
    .unwrap();
    game.load_internal_card(
        "frozen-foe",
        &WellFormedCardProgram::check(CardProgram {
            abilities: vec![],
            card_play_costs: vec![],
        })
        .unwrap(),
    )
    .unwrap();
    game
}

fn position(card: &str, count: usize, necro: bool) -> Value {
    let mut value = draw_position();
    value["players"]["P1"]["leader"]["life"] = json!(10_u8);
    value["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":card}]);
    value["players"]["P1"]["zones"]["deck"] = json!([{"id":"top","card":"BP01-037"},{"id":"next","card":"BP01-037"},{"id":"last","card":"BP01-037"}]);
    value["players"]["P1"]["zones"]["cemetery"] = json!((0..count).map(|i| json!({"id":format!("grave-{i}"),"card":if necro { "BP01-037" } else { "BP01-065" }})).collect::<Vec<_>>());
    value["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"frozen-foe"}]);
    value
}

fn finish(game: &mut Game, mut play: CardPlay, mode: u64) -> bool {
    let mut targeted = false;
    while let CardPlay::Awaiting(question) = play {
        let answer = if let InputDomain::Targets(domain) = &question.domain {
            targeted = true;
            Answer::Targets(vec![domain.members[0].handle])
        } else if matches!(question.domain, InputDomain::Modes { .. }) {
            Answer::Modes(vec![ModeId(mode)])
        } else if matches!(question.domain, InputDomain::WardEntry { .. }) {
            Answer::WardEntry(false)
        } else {
            panic!("printed target or mode")
        };
        play = game
            .answer_internal_card(question.actor, question.token, answer)
            .unwrap();
    }
    while game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
        game.resume_internal_card().unwrap();
    }
    assert!(
        !matches!(play, CardPlay::Cancelled),
        "the printed play has legal choices and payment"
    );
    targeted
}

fn trigger(game: &mut Game, mode: u64) -> bool {
    let question = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &question.domain else {
        panic!("pending printed trigger")
    };
    assert_eq!(options.len(), 1, "one printed occurrence is pending");
    let play = game
        .answer_internal_card(
            question.actor,
            question.token,
            Answer::Pending(options[0].handle),
        )
        .unwrap();
    finish(game, play, mode)
}

#[test]
fn bp19_088_and_alias_lastword_count_the_source_cemetery_entry_before_mode_one() {
    for card in ["BP19-088", "BP19-P25"] {
        for count in [9_usize, 10] {
            let mut value = position(card, count - 1, true);
            value["turn"]["active"] = json!("P2");
            value["players"]["P1"]["zones"]["hand"] = json!([]);
            value["players"]["P1"]["zones"]["field"] =
                json!([{"id":"source","card":card,"state":{"acted":true}}]);
            let mut game = batch_game(&value);
            assert_eq!(
                game.internal_rule_action(
                    &json!({"do":"attack","attacker":"enemy","target":"source"})
                )
                .unwrap()
                .outcome,
                "resolved"
            );
            let quick = game.internal_quick_choice().unwrap().unwrap();
            assert!(
                matches!(
                    game.answer_internal_card(quick.actor, quick.token, Answer::Quick(None))
                        .unwrap(),
                    CardPlay::Continued(_)
                ),
                "passing Quick commits combat damage before Lastword"
            );
            let before = game.projection(View::Referee).unwrap();
            assert_eq!(before["P1"]["cemetery"].as_array().unwrap().len(), count);
            let battle_damage = before["objects"]["enemy"]["damage"].as_u64().unwrap();
            assert!(
                trigger(&mut game, 1),
                "mode one selects its formal target even below NC ten"
            );
            assert_eq!(
                game.projection(View::Referee).unwrap()["objects"]["enemy"]["damage"],
                battle_damage + if count == 10 { 2 } else { 0 }
            );
        }
    }
}
