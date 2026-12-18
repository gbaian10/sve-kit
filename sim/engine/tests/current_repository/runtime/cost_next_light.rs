#![expect(
    clippy::default_numeric_fallback,
    reason = "Synthetic costs and PP expectations use signed integers."
)]
use super::*;
use alloc::collections::BTreeMap;
use sve_engine::game::internal::SearchAnswer;

struct Fixture {
    selection: SelectedEffects,
    programs: Vec<(String, WellFormedCardProgram)>,
}
fn fixture() -> &'static Fixture {
    static FIXTURE: OnceLock<Fixture> = OnceLock::new();
    FIXTURE.get_or_init(|| {
        let (mut snapshot, keywords, mut input) = inputs().clone();
        let mut programs = Vec::new();
        for (id, name, cost, traits, spell, evolve) in [
            ("light-yokai", "light-yokai", 3, vec!["妖怪"], false, false),
            ("light-enjoy", "light-enjoy", 3, vec!["宴楽"], false, false),
            ("light-wizard", "light-wizard", 3, vec!["魔法使い"], false, false),
            ("light-prison", "light-prison", 3, vec!["八獄"], false, false),
            ("light-hunter", "light-hunter", 3, vec!["絶傑", "狩人"], false, false),
            ("light-treasure", "light-treasure", 3, vec!["財宝"], false, false),
            ("light-nightmare", "light-nightmare", 3, vec!["NIGHTMARE"], false, false),
            ("light-passion", "light-passion", 3, vec!["パッション"], true, false),
            ("light-spell", "light-spell", 1, vec![], true, false),
            ("light-ann", "アンの大魔法", 5, vec!["学院"], true, false),
            ("light-soo", "独尊龍・スーロン", 1, vec![], false, true),
            ("light-octo", "簒奪の団結者", 1, vec![], false, true),
            ("light-ann-base", "精彩の魔導・アン", 1, vec![], false, true),
            ("light-jun", "ジュン", 1, vec![], false, true),
            ("light-brawler", "鉄拳の獣戦士", 1, vec![], false, true),
        ] {
            let face = json!({"name":name,"card_type":if spell {"スペル"} else {"フォロワー"},"card_class":"ニュートラル","cost":cost.to_string(),"power":if spell {"-"} else {"1"},"hp":if spell {"-"} else {"1"},"traits":traits,"text":null,"sections":[]});
            snapshot.push_str(&json!({"number":id,"faces":[face]}).to_string()); snapshot.push('\n');
            input["documents"].as_array_mut().unwrap().push(json!([format!("{id}.yaml"),json!({"format":1,"kind":"fixture_cards","cards":{id:{"status":"complete"}}}).to_string()]));
            let program = if evolve {
                let mut tree = expanded::tree().clone();
                tree["cards"] = json!({id:tree["cards"]["synthetic-evolution"]});
                lowerer().lower(&tree).unwrap().remove(id).unwrap()
            } else if spell {
                let mut tree = expanded::spell_tree().clone();
                let mut candidate = tree["cards"]["SD03-005"].clone();
                candidate["abilities"][0]["spell"] = json!({"do":[]});
                tree["cards"] = json!({id:candidate});
                lowerer().lower_with_printed_costs(&tree, &BTreeMap::from([(id.to_owned(), Nat(u64::try_from(cost).unwrap()))])).unwrap().remove(id).unwrap()
            } else { WellFormedCardProgram::check(CardProgram{abilities:vec![],card_play_costs:vec![]}).unwrap() };
            programs.push((id.to_owned(),program));
        }
        Fixture { selection:repository::selection_with_rules_from(&snapshot,&keywords,&input), programs }
    })
}
fn game(initial: &Value) -> Game {
    let fixture = fixture();
    let mut game = Game::from_selected_effects(
        fixture.selection.clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "cost-next-light",
    )
    .unwrap();
    for (id, program) in &fixture.programs {
        game.load_internal_card(id, program).unwrap();
    }
    game
}
#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "The scenarios reject every unhandled question."
)]
fn finish(game: &mut Game, mut result: CardPlay) {
    while let CardPlay::Awaiting(question) = result {
        let answer = match &question.domain {
            InputDomain::Targets(domain) => Answer::Targets(
                domain
                    .members
                    .iter()
                    .take(
                        usize::try_from(
                            domain
                                .cardinality
                                .maximum
                                .unwrap_or(domain.cardinality.minimum)
                                .0,
                        )
                        .unwrap(),
                    )
                    .map(|member| member.handle)
                    .collect(),
            ),
            InputDomain::WardEntry { .. } => Answer::WardEntry(false),
            InputDomain::CostMaterials(domain) => Answer::CostMaterials(
                domain
                    .members
                    .iter()
                    .take(usize::try_from(domain.cardinality.minimum.0).unwrap())
                    .map(|member| member.handle)
                    .collect(),
            ),
            InputDomain::Search(domain) => Answer::Search(SearchAnswer::Ungrouped(
                domain
                    .cards
                    .iter()
                    .take(
                        usize::try_from(
                            domain
                                .cardinality
                                .maximum
                                .unwrap_or(domain.cardinality.minimum)
                                .0,
                        )
                        .unwrap(),
                    )
                    .map(|member| member.handle)
                    .collect(),
            )),
            InputDomain::TokenCapacity { .. } => Answer::TokenCapacity(0),
            InputDomain::Modes { modes, count, .. } => Answer::Modes(
                modes
                    .iter()
                    .copied()
                    .take(usize::try_from(count.0).unwrap())
                    .collect(),
            ),
            _ => panic!("unexpected migration question"),
        };
        result = game
            .answer_internal_card(question.actor, question.token, answer)
            .unwrap();
    }
    drain(game);
}
fn drain(game: &mut Game) {
    while game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
        game.resume_internal_card().unwrap();
    }
    while let Some(question) = game.internal_pending_choice().unwrap() {
        let InputDomain::Pending(options) = &question.domain else {
            panic!("pending")
        };
        let result = game
            .answer_internal_card(
                question.actor,
                question.token,
                Answer::Pending(options[0].handle),
            )
            .unwrap();
        finish(game, result);
    }
}
fn play(game: &mut Game, id: &str) {
    let result = game.play_internal_card(id, PlayerId { seat: 1 }).unwrap();
    finish(game, result);
}
fn pp(game: &Game) -> i64 {
    game.projection(View::Referee).unwrap()["P1"]["pp"]["current"]
        .as_i64()
        .unwrap()
}
fn position(source: &str, candidate: &str) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["hand"] =
        json!([{"id":"source","card":source},{"id":"candidate","card":candidate}]);
    initial
}
#[test]
fn eldias_zero_pp_activation_discounts_both_required_traits_and_uses_its_quota() {
    let mut initial = position("BP20-001", "light-hunter");
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"candidate","card":"light-hunter"}]);
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"source","card":"BP20-001"}]);
    let mut game = game(&initial);
    let id = fixture().selection.current["BP20-001"]
        .program
        .card()
        .abilities
        .iter()
        .find(|a| a.node.kind == AbilityKind::Activated)
        .unwrap()
        .node
        .id;
    let result = game
        .activate_internal_card("source", id, PlayerId { seat: 1 })
        .unwrap();
    finish(&mut game, result);
    play(&mut game, "candidate");
    assert_eq!(pp(&game), 9);
    game.activate_internal_card("source", id, PlayerId { seat: 1 })
        .unwrap_err();
}
#[test]
fn formation_fills_ex_then_discounts_only_a_royal_token() {
    let mut initial = position("BP22-030", "BP01-171");
    initial["players"]["P1"]["zones"]["ex"] =
        json!([{"id":"old1","card":"BP01-171"},{"id":"old2","card":"BP01-171"}]);
    let mut game = game(&initial);
    play(&mut game, "source");
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(state["P1"]["ex"].as_array().unwrap().len(), 5);
    let token = state["P1"]["ex"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .find(|id| !id.starts_with("old"))
        .unwrap()
        .to_owned();
    play(&mut game, &token);
    assert_eq!(pp(&game), 9);
}
