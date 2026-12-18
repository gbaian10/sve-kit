use super::*;

fn batch_selection() -> &'static SelectedEffects {
    static SELECTED: OnceLock<SelectedEffects> = OnceLock::new();
    SELECTED.get_or_init(|| {
        let (mut snapshot, keywords, mut input) = inputs().clone();
        let prints = snapshot.lines().map(|line| serde_json::from_str::<Value>(line).unwrap()).collect::<Vec<_>>();
        for (number, base, name, kind, traits) in [
            ("gate-machine", "BP01-037", "machine material", "フォロワー", vec!["機械"]),
            ("gate-sea", "BP01-037", "sea material", "フォロワー", vec!["海洋"]),
            ("gate-academy", "BP01-037", "academy material", "フォロワー", vec!["学院"]),
            ("gate-commander", "BP01-037", "commander material", "アミュレット", vec!["指揮官"]),
            ("gate-amulet", "BP01-037", "amulet material", "アミュレット", vec![]),
            ("gate-normal", "BP01-037", "ordinary material", "フォロワー", vec![]),
            ("gate-god", "BP01-037", "ゴッド・オブ・カース", "フォロワー", vec![]),
            ("gate-lumiore", "BP01-037", "金色の威信・リュミオール", "フォロワー", vec![]),
            ("form-dealer", "BP17-028", "ヴァローナディーラー", "フォロワー・エボルヴ", vec![]),
            ("form-dance", "BP22-061", "黒白の乱舞・ノール＆ブラン", "フォロワー・エボルヴ", vec![]),
        ] {
            let mut face = prints.iter().find(|entry| entry["number"] == base).unwrap()["faces"][0].clone();
            face["name"] = json!(name);
            face["card_type"] = json!(kind);
            face["traits"] = json!(traits);
            face["text"] = Value::Null;
            face["sections"] = json!([]);
            if base == "BP01-037" {
                face["hp"] = json!("10");
                face["power"] = json!("5");
            }
            if kind == "アミュレット" {
                face["hp"] = json!("-");
                face["power"] = json!("-");
            }
            snapshot.push_str(&json!({"number":number,"faces":[face]}).to_string());
            snapshot.push('\n');
            input["documents"].as_array_mut().unwrap().push(json!([
                format!("{number}.yaml"),
                format!("format: 1\nkind: fixture_cards\ncards:\n  {number}:\n    status: complete\n")
            ]));
        }
        repository::select(&snapshot, &keywords, &input).unwrap()
    })
}

fn batch_game(value: &Value) -> Game {
    let mut game = Game::from_selected_effects(
        batch_selection().clone(),
        value,
        &Value::Null,
        &Value::Null,
        "ability-gates",
    )
    .unwrap();
    let empty = WellFormedCardProgram::check(CardProgram {
        abilities: vec![],
        card_play_costs: vec![],
    })
    .unwrap();
    for number in [
        "gate-machine",
        "gate-sea",
        "gate-academy",
        "gate-commander",
        "gate-amulet",
        "gate-normal",
        "gate-god",
        "gate-lumiore",
        "form-dealer",
        "form-dance",
    ] {
        game.load_internal_card(number, &empty).unwrap();
    }
    game
}

fn position(card: &str) -> Value {
    let mut value = draw_position();
    value["players"]["P1"]["zones"]["field"] = json!([{"id":"source","card":card}]);
    value["players"]["P1"]["zones"]["deck"] = json!([{"id":"drawn","card":"gate-normal"}]);
    value["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"gate-normal"}]);
    value
}

fn material(value: &mut Value, zone: &str, card: &str, count: usize) {
    let cards = (0..count).map(|i| json!({"id":format!("material-{i}"),"card":card}));
    if let Some(existing) = value["players"]["P1"]["zones"][zone].as_array_mut() {
        existing.extend(cards);
    } else {
        value["players"]["P1"]["zones"][zone] = json!(cards.collect::<Vec<_>>());
    }
}

fn finish(game: &mut Game, mut play: CardPlay) {
    while let CardPlay::Awaiting(question) = play {
        let InputDomain::Targets(domain) = &question.domain else {
            panic!("formal target")
        };
        play = game
            .answer_internal_card(
                question.actor,
                question.token,
                Answer::Targets(vec![domain.members[0].handle]),
            )
            .unwrap();
    }
    resolved(play);
}

fn activate(game: &mut Game, card: &str, ordinal: usize, allowed: bool) {
    let id = batch_selection().current[card]
        .program
        .card()
        .abilities
        .iter()
        .filter(|entry| entry.node.kind == AbilityKind::Activated)
        .nth(ordinal)
        .unwrap()
        .node
        .id;
    let before = format!("{game:?}");
    let result = game.activate_internal_card("source", id, PlayerId { seat: 1 });
    if allowed {
        finish(game, result.unwrap());
    } else {
        assert!(
            matches!(result, Err(EngineFailure::IllegalPlay(_))),
            "the printed condition prevents use"
        );
        assert!(
            format!("{game:?}") == before,
            "refusal creates no choices and pays no costs"
        );
    }
}

fn source_paid(state: &Value) {
    assert!(
        state["P1"]["cemetery"]
            .as_array()
            .unwrap()
            .iter()
            .any(|object| object == "source"),
        "the source pays its printed cemetery cost"
    );
}

#[test]
fn bp15_105_requires_three_cemetery_amulets_before_paying_itself() {
    for count in [2_usize, 3] {
        let mut value = position("BP15-105");
        material(&mut value, "cemetery", "gate-amulet", count);
        let mut game = batch_game(&value);
        activate(&mut game, "BP15-105", 0, count == 3);
        if count == 3 {
            let state = game.projection(View::Referee).unwrap();
            source_paid(&state);
            assert_eq!(state["objects"]["enemy"]["damage"], 2_u8);
            assert_eq!(state["P1"]["cemetery"].as_array().unwrap().len(), 4);
        }
    }
}

fn evolve(game: &mut Game, card: &str, discounted: bool, cost: u8, allowed: bool) {
    let id = batch_selection().current[card]
        .program
        .card()
        .abilities
        .iter()
        .filter(|entry| {
            matches!(
                entry.node.source.origin,
                AbilityOrigin::Keyword {
                    keyword: KeywordId::Evolution,
                    ..
                }
            )
        })
        .nth(usize::from(discounted))
        .unwrap()
        .node
        .id;
    let before = game.projection(View::Referee).unwrap();
    let result = game.internal_rule_action(&json!({"do":"evolve","source":"source","evolve_card":"form","definition":id.0,"pay":{"pp":cost}})).unwrap();
    if allowed {
        assert_eq!(
            result.outcome, "resolved",
            "the chosen printed evolution option is usable"
        );
        assert_eq!(
            game.projection(View::Referee).unwrap()["P1"]["pp"]["current"],
            10_u8.checked_sub(cost).unwrap(),
            "the chosen option pays exactly its printed PP cost"
        );
    } else {
        assert_eq!(
            result.outcome, "cannot-evolve",
            "the discounted option is unavailable below its gate"
        );
        assert_eq!(
            result.events,
            Vec::<Value>::new(),
            "a refusal publishes no events"
        );
        assert_eq!(
            game.projection(View::Referee).unwrap(),
            before,
            "the rejected discount spends no PP or evolution card"
        );
    }
}

#[test]
fn bp22_060_named_lumiore_unlocks_one_pp_without_removing_the_normal_four_pp_option() {
    for card in ["BP22-060", "PR-602"] {
        for present in [false, true] {
            let mut value = position(card);
            if present {
                material(&mut value, "field", "gate-lumiore", 1);
            }
            value["players"]["P1"]["zones"]["evolve_deck"] =
                json!([{"id":"form","card":"form-dance"}]);
            evolve(&mut batch_game(&value), card, true, 1, present);
            evolve(&mut batch_game(&value), card, false, 4, true);
        }
    }
}
