use super::*;
use alloc::collections::BTreeMap;
use sve_engine::game::internal::SearchAnswer;

fn face(name: &str, kind: &str) -> Value {
    let follower = kind == "フォロワー";
    json!({"name":name,"card_type":kind,"card_class":"ニュートラル","cost":"1",
        "power":if follower {"2"} else {"-"},"hp":if follower {"10"} else {"-"},
        "traits":[],"text":Value::Null,"sections":[]})
}
fn fixture() -> &'static (SelectedEffects, BTreeMap<String, WellFormedCardProgram>) {
    static FIXTURE: OnceLock<(SelectedEffects, BTreeMap<String, WellFormedCardProgram>)> =
        OnceLock::new();
    FIXTURE.get_or_init(|| {
        let (mut snapshot, keywords, mut input) = inputs().clone();
        let controls = [
            ("named-plain", face("plain", "スペル")),
            ("named-enemy", face("enemy", "フォロワー")),
            ("named-bouncer", face("bouncer", "アミュレット")),
            ("named-plain-follower", face("no Storm", "フォロワー")),
            ("BP21-013-match", face("ソードラビット", "フォロワー")),
            ("BP21-013-name", face("wrong name", "フォロワー")),
            ("BP21-013-kind", face("ソードラビット", "アミュレット")),
        ];
        for (number, card_face) in controls {
            append(&mut snapshot, &mut input, number, &card_face);
        }
        let mut tree = expanded::tree().clone();
        let mut producer = tree["cards"]["synthetic-evolution"].clone();
        producer["abilities"][0].as_object_mut().unwrap().remove("evolve");
        producer["abilities"][0]["activate"] = json!({"cost":{"pp":0_u8},"do":[{"move":{"ref":{"who":"self","zone":"field","kind":"follower"},"to":"hand"}}]});
        tree["cards"] = json!({"named-bouncer":producer});
        (repository::selection_with_rules_from(&snapshot,&keywords,&input),lowerer().lower(&tree).unwrap())
    })
}
fn build(initial: &Value) -> Game {
    let (selected, programs) = fixture();
    let mut game = Game::from_selected_effects(
        selected.clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "named-hand-entry",
    )
    .unwrap();
    let empty = WellFormedCardProgram::check(CardProgram {
        abilities: vec![],
        card_play_costs: vec![],
    })
    .unwrap();
    for name in [
        "named-plain",
        "named-enemy",
        "named-plain-follower",
        "BP21-013-match",
        "BP21-013-name",
        "BP21-013-kind",
    ] {
        game.load_internal_card(name, &empty).unwrap();
    }
    for (number, program) in programs {
        game.load_internal_card(number, program).unwrap();
    }
    game
}
fn finish(game: &mut Game, mut play: CardPlay, trace: &mut Vec<Vec<String>>) {
    while let CardPlay::Awaiting(question) = play {
        let answer = match &question.domain {
            InputDomain::Targets(domain) => {
                trace.push(
                    domain
                        .members
                        .iter()
                        .filter_map(|member| member.card.clone())
                        .collect(),
                );
                Answer::Targets(
                    domain
                        .members
                        .iter()
                        .take(usize::try_from(domain.cardinality.maximum.unwrap().0).unwrap())
                        .map(|member| member.handle)
                        .collect(),
                )
            }
            InputDomain::CostMaterials(domain) => Answer::CostMaterials(
                domain
                    .members
                    .iter()
                    .take(usize::try_from(domain.cardinality.minimum.0).unwrap())
                    .map(|member| member.handle)
                    .collect(),
            ),
            InputDomain::Search(domain) => {
                trace.push(domain.cards.iter().map(|card| card.card.clone()).collect());
                let mut preferred = domain.cards.iter().collect::<Vec<_>>();
                preferred.sort_by_key(|card| !card.card.ends_with("-match"));
                Answer::Search(SearchAnswer::Ungrouped(
                    preferred
                        .iter()
                        .take(usize::try_from(domain.cardinality.maximum.unwrap().0).unwrap())
                        .map(|card| card.handle)
                        .collect(),
                ))
            }
            InputDomain::Modes { .. } => Answer::Modes(vec![ModeId(1)]),
            InputDomain::WardEntry { .. } => Answer::WardEntry(false),
            InputDomain::OptionalCost => Answer::OptionalCost(true),
            _ => panic!("unexpected named entry choice: {:?}", question.domain),
        };
        play = game
            .answer_internal_card(question.actor, question.token, answer)
            .unwrap();
    }
    assert!(
        !matches!(play, CardPlay::Cancelled),
        "the printed instruction resolves"
    );
}
fn settle(game: &mut Game, trace: &mut Vec<Vec<String>>) {
    loop {
        if game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
            game.resume_internal_card().unwrap();
        }
        let Some(question) = game.internal_pending_choice().unwrap() else {
            break;
        };
        let InputDomain::Pending(options) = &question.domain else {
            panic!("pending named entry trigger")
        };
        let play = game
            .answer_internal_card(
                question.actor,
                question.token,
                Answer::Pending(options[0].handle),
            )
            .unwrap();
        finish(game, play, trace);
    }
}
fn position(number: &str, alias: &str) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["hand"] = json!([
        {"id":"matching","card":format!("{number}-match")},
        {"id":"wrong-name","card":format!("{number}-name")},{"id":"wrong-kind","card":format!("{number}-kind")}
    ]);
    initial["players"]["P1"]["zones"]["deck"] = json!([
        {"id":"found","card":format!("{number}-match")},{"id":"deck-name","card":format!("{number}-name")},{"id":"deck-kind","card":format!("{number}-kind")},{"id":"plain","card":"named-plain"}
    ]);
    initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"named-enemy"}]);
    initial["players"]["P1"]["zones"]["field"] =
        json!([{"id":"source","card":alias},{"id":"producer","card":"named-bouncer"}]);
    initial
}
fn candidates(trace: &[Vec<String>], mut expected: Vec<String>) {
    let mut actual = trace.last().unwrap().clone();
    actual.sort();
    expected.sort();
    assert_eq!(
        actual, expected,
        "the printed name and kind expose exactly the legal candidates"
    );
}
fn activate(game: &mut Game, number: &str, trace: &mut Vec<Vec<String>>) {
    let (source, ability) = if number == "BP21-013" {
        (
            "producer",
            fixture().1["named-bouncer"].card().abilities[0].node.id,
        )
    } else {
        (
            "source",
            fixture().0.current[number]
                .program
                .card()
                .abilities
                .iter()
                .find(|ability| ability.node.kind == AbilityKind::Activated)
                .unwrap()
                .node
                .id,
        )
    };
    let play = game
        .activate_internal_card(source, ability, PlayerId { seat: 1 })
        .unwrap();
    finish(game, play, trace);
    settle(game, trace);
}
#[track_caller]
fn verify(game: &Game, alias: &str, trace: &[Vec<String>]) {
    candidates(trace, vec!["BP21-013-match".to_owned(), alias.to_owned()]);
    let state = game.projection(View::Referee).unwrap();
    assert!(
        state["P1"]["field"]
            .as_array()
            .unwrap()
            .contains(&json!("matching")),
        "the selected named card reaches the printed destination"
    );
    for rejected in ["wrong-name", "wrong-kind"] {
        assert!(
            state["P1"]["hand"]
                .as_array()
                .unwrap()
                .contains(&json!(rejected)),
            "the name or kind counterexample stays in hand"
        );
    }
}

#[test]
fn bp21_013_bounce_can_select_the_returned_named_source() {
    let number = "BP21-013";
    let selected = &fixture().0;
    let identity = &selected.current[number].card_id;
    for (alias, _) in selected
        .current
        .iter()
        .filter(|(_, card)| &card.card_id == identity)
    {
        let mut game = build(&position(number, alias));
        let mut trace = vec![];
        activate(&mut game, number, &mut trace);
        verify(&game, alias, &trace);
    }
}

fn any_position(source: &str) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"source","card":source}]);
    initial["players"]["P1"]["zones"]["deck"] = json!(
        (0_u8..8)
            .map(|i| json!({"id":format!("d{i}"),"card":"named-plain"}))
            .collect::<Vec<_>>()
    );
    initial["players"]["P2"]["zones"]["field"] =
        json!([{"id":"enemy","card":"named-enemy","state":{"acted":true}}]);
    initial
}
fn answer_any_entry(game: &mut Game, play: CardPlay, maximum: u64, mut expected: Vec<String>) {
    let CardPlay::Awaiting(question) = play else {
        panic!("expected the private any-card entry question")
    };
    let InputDomain::Targets(domain) = &question.domain else {
        panic!("expected hand targets")
    };
    assert_eq!(
        domain.cardinality.minimum.0, 0_u64,
        "any permits choosing zero cards"
    );
    assert_eq!(
        domain.cardinality.maximum.unwrap().0,
        maximum,
        "the private any bound equals the free field slots"
    );
    let mut actual = domain
        .members
        .iter()
        .filter_map(|member| member.card.clone())
        .collect::<Vec<_>>();
    actual.sort();
    expected.sort();
    assert_eq!(
        actual, expected,
        "any offers exactly the eligible hand cards"
    );
    let answer = Answer::Targets(
        domain
            .members
            .iter()
            .take(usize::try_from(maximum).unwrap())
            .map(|member| member.handle)
            .collect(),
    );
    let next = game
        .answer_internal_card(question.actor, question.token, answer)
        .unwrap();
    let mut trace = vec![];
    finish(game, next, &mut trace);
    settle(game, &mut trace);
}
fn castle(number: &str) {
    let selected = &fixture().0;
    let identity = &selected.current[number].card_id;
    for (alias, _) in selected
        .current
        .iter()
        .filter(|(_, card)| &card.card_id == identity)
    {
        let mut initial = any_position(alias);
        let mut hand = (0_u8..6)
            .map(|i| json!({"id":format!("storm{i}"),"card":"BP01-048"}))
            .collect::<Vec<_>>();
        hand.extend([
            json!({"id":"no-storm","card":"named-plain-follower"}),
            json!({"id":"spell","card":"named-plain"}),
            json!({"id":"conditional-storm","card":"BP03-028"}),
        ]);
        initial["players"]["P1"]["zones"]["hand"] = json!(hand);
        let mut game = build(&initial);
        let ability = selected.current[number]
            .program
            .card()
            .abilities
            .iter()
            .rev()
            .find(|ability| ability.node.kind == AbilityKind::Activated)
            .unwrap()
            .node
            .id;
        let play = game
            .activate_internal_card("source", ability, PlayerId { seat: 1 })
            .unwrap();
        answer_any_entry(&mut game, play, 5, vec!["BP01-048".to_owned(); 6]);
        let state = game.projection(View::Referee).unwrap();
        assert_eq!(
            state["P1"]["field"].as_array().unwrap().len(),
            5_usize,
            "only five Storm followers enter after the source cost leaves"
        );
        assert_eq!(
            state["P1"]["pp"]["current"], 0_u8,
            "the activation pays ten PP"
        );
        assert!(
            state["P1"]["cemetery"]
                .as_array()
                .unwrap()
                .contains(&json!("source")),
            "the source pays its own cemetery cost"
        );
        assert!(
            state["P1"]["hand"]
                .as_array()
                .unwrap()
                .contains(&json!("storm5")),
            "the sixth eligible follower stays in hand"
        );
        for i in 0_u8..5 {
            let id = format!("storm{i}");
            assert_eq!(
                state["objects"][&id]["power"], 5_u8,
                "every entered Storm follower gains two power"
            );
            assert_eq!(
                state["objects"][&id]["hp"], 5_u8,
                "every entered Storm follower gains two health"
            );
        }
    }
}
#[test]
fn bp03_025_any_storm_entry_uses_free_slots_and_buffs_every_entry() {
    castle_search_and_buff("BP03-025");
    castle("BP03-025");
}

fn castle_search_and_buff(number: &str) {
    let selected = &fixture().0;
    let identity = &selected.current[number].card_id;
    for (alias, _) in selected
        .current
        .iter()
        .filter(|(_, card)| &card.card_id == identity)
    {
        let mut initial = any_position("BP01-048");
        initial["players"]["P1"]["zones"]["field"] =
            json!([{"id":"ally","card":"BP01-048"},{"id":"conditional","card":"BP03-028"}]);
        initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":alias}]);
        initial["players"]["P1"]["zones"]["deck"] = json!([{"id":"found-storm","card":"BP01-048"},{"id":"not-printed-storm","card":"BP03-028"},{"id":"not-a-follower","card":"named-plain"}]);
        let mut game = build(&initial);
        let mut trace = vec![];
        let play = game
            .play_internal_card("source", PlayerId { seat: 1 })
            .unwrap();
        finish(&mut game, play, &mut trace);
        settle(&mut game, &mut trace);
        candidates(&trace, vec!["BP01-048".to_owned()]);
        assert!(
            game.projection(View::Referee).unwrap()["P1"]["hand"]
                .as_array()
                .unwrap()
                .contains(&json!("found-storm")),
            "the Fanfare searches only a printed Storm follower"
        );
        activate(&mut game, number, &mut trace);
        candidates(&trace, vec!["BP01-048".to_owned()]);
        let state = game.projection(View::Referee).unwrap();
        assert_eq!(
            state["objects"]["ally"]["power"], 4_u8,
            "the first activation gives the currently Storm ally one power"
        );
        assert_eq!(
            state["objects"]["ally"]["hp"], 3_u8,
            "the first activation does not change health"
        );
        assert!(
            state["P1"]["cemetery"]
                .as_array()
                .unwrap()
                .contains(&json!("source")),
            "the first activation pays its source cemetery cost"
        );
    }
}
