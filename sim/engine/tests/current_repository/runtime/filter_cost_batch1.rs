use super::*;
use alloc::collections::BTreeMap;
use sve_engine::game::internal::{SearchAnswer, SearchDomain};

fn empty() -> WellFormedCardProgram {
    WellFormedCardProgram::check(CardProgram {
        abilities: vec![],
        card_play_costs: vec![],
    })
    .unwrap()
}
fn companion(
    snapshot: &mut String,
    input: &mut Value,
    number: &str,
    name: &str,
    spell: bool,
    cost: u8,
) {
    append(
        snapshot,
        input,
        number,
        &json!({
            "name":name,"card_class":"ニュートラル","card_type":if spell {"スペル"} else {"フォロワー"},
            "traits":[],"cost":cost.to_string(),"power":if spell {"-"} else {"1"},
            "hp":if spell {"-"} else {"3"},"text":null,"sections":[]
        }),
    );
}
fn prepared() -> &'static (SelectedEffects, BTreeMap<String, WellFormedCardProgram>) {
    static READY: OnceLock<(SelectedEffects, BTreeMap<String, WellFormedCardProgram>)> =
        OnceLock::new();
    READY.get_or_init(|| {
        let (mut snapshot, keywords, mut input) = inputs().clone();
        let mut programs = BTreeMap::new();
        for (number, spell, cost) in [
            ("CP02-048-good", true, 3),
            ("CP02-048-costly", true, 4),
            ("CP02-048-kind", false, 3),
        ] {
            companion(&mut snapshot, &mut input, number, number, spell, cost);
            programs.insert(number.to_owned(), empty());
        }
        let base = "CP02-048-base";
        companion(&mut snapshot, &mut input, base, "城ヶ崎莉嘉", false, 0);
        let mut tree = expanded::tree().clone();
        tree["cards"] = json!({base:tree["cards"]["synthetic-evolution"]});
        programs.insert(
            base.to_owned(),
            lowerer().lower(&tree).unwrap().remove(base).unwrap(),
        );
        let selected = repository::selection_with_rules_from(&snapshot, &keywords, &input);
        (selected, programs)
    })
}
fn fixture(initial: &Value) -> Game {
    let (selected, programs) = prepared();
    let mut game = Game::from_selected_effects(
        selected.clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "cost-batch",
    )
    .unwrap();
    for (number, program) in programs {
        game.load_internal_card(number, program).unwrap();
    }
    game
}
fn settle(game: &mut Game, mut play: CardPlay) -> CardPlay {
    while let CardPlay::Awaiting(question) = &play {
        let answer = if matches!(question.domain, InputDomain::WardEntry { .. }) {
            Answer::WardEntry(false)
        } else if matches!(question.domain, InputDomain::OptionalCost) {
            Answer::OptionalCost(true)
        } else {
            break;
        };
        play = game
            .answer_internal_card(question.actor, question.token, answer)
            .unwrap();
    }
    play
}
fn trigger(game: &mut Game, number: &str, line: u64) -> CardPlay {
    let question = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &question.domain else {
        panic!("pending")
    };
    let handle = options
        .iter()
        .find(|option| option.card == number && option.line == line)
        .unwrap()
        .handle;
    let play = game
        .answer_internal_card(question.actor, question.token, Answer::Pending(handle))
        .unwrap();
    settle(game, play)
}
fn found(game: &mut Game, play: CardPlay, expected: &[&str]) {
    let CardPlay::Awaiting(question) = play else {
        panic!("search choice")
    };
    let InputDomain::Search(SearchDomain {
        cards, cardinality, ..
    }) = &question.domain
    else {
        panic!("search domain")
    };
    let mut actual = cards
        .iter()
        .map(|card| card.card.as_str())
        .collect::<Vec<_>>();
    actual.sort_unstable();
    assert_eq!(
        actual, expected,
        "the private domain contains exactly the qualifying printings"
    );
    assert_eq!(
        cardinality.minimum,
        Nat(0),
        "conditional private search retains its find-failure exception"
    );
    let answer = game
        .answer_internal_card(
            question.actor,
            question.token,
            Answer::Search(SearchAnswer::Ungrouped(vec![cards[0].handle])),
        )
        .unwrap();
    resolved(settle(game, answer));
}
fn initial(number: &str) -> Value {
    let mut state = draw_position();
    state["players"]["P1"]["zones"]["deck"] = json!([
        json!({"id":"good","card":format!("{number}-good")}),
        json!({"id":"costly","card":format!("{number}-costly")}),
        json!({"id":"kind","card":format!("{number}-kind")}),
    ]);
    state["players"]["P1"]["leader"]["life"] = json!(10_u8);
    state["players"]["P1"]["zones"]["hand"] = json!([]);
    state["players"]["P1"]["zones"]["field"] =
        json!([{"id":"source","card":format!("{number}-base")}]);
    state["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"form","card":number}]);
    state
}
fn evolve(game: &mut Game, number: &str, line: u64) -> CardPlay {
    game.internal_rule_action(
        &json!({"do":"evolve","source":"source","evolve_card":"form","pay":{"pp":1_u8}}),
    )
    .unwrap();
    trigger(game, number, line)
}
fn search(game: &mut Game, play: CardPlay, number: &str, zone: &str) {
    found(game, play, &[&format!("{number}-good")]);
    let projection = game.projection(View::Referee).unwrap();
    assert!(
        projection["P1"][zone]
            .as_array()
            .unwrap()
            .iter()
            .any(|id| id == "good"),
        "the selected card reaches the printed destination"
    );
    assert!(
        projection["objects"]
            .as_object()
            .unwrap()
            .get("costly")
            .is_none_or(|o| o["zone"] != "field"),
        "a card above the printed cost bound cannot enter"
    );
}

#[test]
fn cp02_048_searches_the_printed_cost_type_and_traits() {
    let mut game = fixture(&initial("CP02-048"));
    let play = evolve(&mut game, "CP02-048", 1);
    search(&mut game, play, "CP02-048", "hand");
}
