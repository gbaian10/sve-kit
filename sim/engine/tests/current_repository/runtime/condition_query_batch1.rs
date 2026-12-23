use super::condition_query_batch3::Choices;
use super::*;
const CHOICES: Choices = Choices {
    reverse_order: false,
    first_mode: false,
};

const CONTROLS: [(&str, &str, &[&str], u8); 2] = [
    ("plain", "普通の仲間", &[], 2),
    ("evolution-BP03-003", "コスモスファング", &[], 1),
];
fn prepared() -> &'static SelectedEffects {
    static READY: OnceLock<SelectedEffects> = OnceLock::new();
    READY.get_or_init(|| {
        let(mut snapshot,keywords,mut input)=inputs().clone();
        for(number,name,traits,cost) in CONTROLS {
            append(&mut snapshot, &mut input, number, &json!({
                "name":name,"card_class":"ニュートラル","card_type":"フォロワー","traits":traits,
                "cost":cost.to_string(),"power":"3","hp":"6","text":null,"sections":[]
            }));
        }
        repository::selection_with_rules_from(&snapshot, &keywords, &input)
    })
}
fn position(number: &str, zone: &str) -> Value {
    let mut state = draw_position();
    state["players"]["P1"]["zones"][zone] = json!([{"id":"source","card":number}]);
    state["players"]["P1"]["zones"]["deck"] =
        json!([{"id":"draw","card":"plain"},{"id":"tail","card":"plain"}]);
    state["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"plain"}]);
    state
}
fn fixture(state: &Value) -> Game {
    let mut game = Game::from_selected_effects(
        prepared().clone(),
        state,
        &Value::Null,
        &Value::Null,
        "query-batch1",
    )
    .unwrap();
    let empty = WellFormedCardProgram::check(CardProgram {
        abilities: vec![],
        card_play_costs: vec![],
    })
    .unwrap();
    game.load_internal_card("plain", &empty).unwrap();
    let mut tree = expanded::tree().clone();
    tree["cards"] = json!({"evolution-BP03-003":tree["cards"]["synthetic-evolution"]});
    let program = lowerer()
        .lower(&tree)
        .unwrap()
        .remove("evolution-BP03-003")
        .unwrap();
    game.load_internal_card("evolution-BP03-003", &program)
        .unwrap();
    game
}
fn trigger(game: &mut Game, number: &str, targets: &[&str]) -> CardPlay {
    let q = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &q.domain else {
        panic!("printed trigger")
    };
    let handle = options.iter().find(|o| o.card == number).unwrap().handle;
    let play = game
        .answer_internal_card(q.actor, q.token, Answer::Pending(handle))
        .unwrap();
    CHOICES.finish(game, play, targets)
}

#[test]
fn bp03_003_real_form_returns_an_ordinary_target_but_destroys_an_evolved_target() {
    for evolved in [false, true] {
        let mut state = position("evolution-BP03-003", "field");
        state["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"form","card":"BP03-003"}]);
        let enemy = if evolved { "BP07-031" } else { "plain" };
        state["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":enemy,"state":{"evolved":evolved,"evolved_with":if evolved {json!("enemy-form")} else {Value::Null}}}]);
        if evolved {
            state["players"]["P2"]["zones"]["evolution"] =
                json!([{"id":"enemy-form","card":"BP07-032"}]);
        }
        let mut game = fixture(&state);
        assert_eq!(
            game.internal_rule_action(
                &json!({"do":"evolve","source":"source","evolve_card":"form","pay":{"pp":1_u8}})
            )
            .unwrap()
            .outcome,
            "resolved"
        );
        resolved(trigger(&mut game, "BP03-003", &[enemy]));
        let view = game.projection(View::Referee).unwrap();
        assert_eq!(view["P2"]["field"], json!([]));
        assert_eq!(
            view["P2"][if evolved { "cemetery" } else { "hand" }],
            json!(["enemy"]),
            "the selected target's current evolved kind selects destruction or return"
        );
    }
}
