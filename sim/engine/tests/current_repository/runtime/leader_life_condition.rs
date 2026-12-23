use super::*;
use sve_engine::game::internal::SearchAnswer;

const PLAYER: PlayerId = PlayerId { seat: 1 };

fn prepared() -> &'static (SelectedEffects, WellFormedCardProgram) {
    static READY: OnceLock<(SelectedEffects, WellFormedCardProgram)> = OnceLock::new();
    READY.get_or_init(|| {
        let (mut snapshot, keywords, mut input) = inputs().clone();
        for (number, name) in [("one", "ordinary"), ("hurter", "hurter")] {
            append(
                &mut snapshot,
                &mut input,
                number,
                &json!({
                    "name":name,"card_class":"ニュートラル","card_type":"フォロワー","cost":"1",
                    "power":"2","hp":"8","traits":[],"text":null,"sections":[]
                }),
            );
        }
        let selected = repository::selection_with_rules_from(&snapshot, &keywords, &input);
        let mut tree = expanded::tree().clone();
        let template = &tree["cards"]["synthetic-evolution"];
        let mut action = template["abilities"][0].clone();
        action.as_object_mut().unwrap().remove("evolve");
        action["activate"] =
            json!({"cost":{"pp":0_u8},"do":[{"life":{"who":"self","delta":-1_i8}}]});
        tree["cards"] = json!({"hurter":{"meta":template["meta"],"abilities":[action]}});
        (
            selected,
            lowerer().lower(&tree).unwrap().remove("hurter").unwrap(),
        )
    })
}
fn game(initial: &Value) -> Game {
    let (selected, hurter) = prepared();
    let mut game = Game::from_selected_effects(
        selected.clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "ready-bp06",
    )
    .unwrap();
    let empty = WellFormedCardProgram::check(CardProgram {
        abilities: vec![],
        card_play_costs: vec![],
    })
    .unwrap();
    game.load_internal_card("one", &empty).unwrap();
    game.load_internal_card("hurter", hurter).unwrap();
    game
}
fn position(number: &str, zone: &str) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["leader"]["life"] = json!(10_u8);
    initial["players"]["P1"]["zones"][zone] = json!([{"id":"source","card":number}]);
    initial["players"]["P1"]["zones"]["deck"] = json!(
        (0..10_u8)
            .map(|i| json!({"id":format!("deck{i}"),"card":"one"}))
            .collect::<Vec<_>>()
    );
    initial["players"]["P2"]["zones"]["field"] =
        json!([{"id":"enemy","card":"one","state":{"acted":true}}]);
    initial
}
fn finish(game: &mut Game, mut step: CardPlay) {
    while let CardPlay::Awaiting(question) = step {
        let answer = match &question.domain {
            InputDomain::Targets(d) => Answer::Targets(
                d.members
                    .iter()
                    .take(usize::try_from(d.cardinality.maximum.unwrap().0).unwrap())
                    .map(|m| m.handle)
                    .collect(),
            ),
            InputDomain::CostMaterials(d) => Answer::CostMaterials(vec![d.members[0].handle]),
            InputDomain::Search(d) => {
                assert_eq!(d.cards.len(), 1, "only the printed filter matches");
                Answer::Search(SearchAnswer::Ungrouped(vec![d.cards[0].handle]))
            }
            InputDomain::Order(d) => Answer::Order(d.iter().rev().map(|m| m.handle).collect()),
            InputDomain::OptionalCost => Answer::OptionalCost(true),
            InputDomain::WardEntry { .. } => Answer::WardEntry(false),
            InputDomain::TokenCapacity { choices } => {
                assert_eq!(
                    choices.len(),
                    2,
                    "one remaining EX slot offers each printed token"
                );
                Answer::TokenCapacity(0)
            }
            _ => panic!("unexpected decision: {:?}", question.domain),
        };
        step = game
            .answer_internal_card(question.actor, question.token, answer)
            .unwrap();
    }
    assert!(
        !matches!(step, CardPlay::Cancelled),
        "printed action has its resources"
    );
    finish_checks(game);
}
fn pending(game: &mut Game) -> CardPlay {
    finish_checks(game);
    let question = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &question.domain else {
        panic!("printed trigger")
    };
    assert_eq!(options.len(), 1, "only the tested ability is pending");
    game.answer_internal_card(
        question.actor,
        question.token,
        Answer::Pending(options[0].handle),
    )
    .unwrap()
}
fn trigger(game: &mut Game) {
    let step = pending(game);
    finish(game, step);
}
fn activate_card(game: &mut Game, number: &str, line: u32) {
    let ability = selection().current[number]
        .program
        .card()
        .abilities
        .iter()
        .find(|a| a.source.line == line)
        .unwrap()
        .node
        .id;
    let step = game
        .activate_internal_card("source", ability, PLAYER)
        .unwrap();
    finish(game, step);
}
#[track_caller]
fn lose_life(game: &mut Game) {
    let ability = prepared().1.card().abilities[0].node.id;
    let step = game
        .activate_internal_card("hurter", ability, PLAYER)
        .unwrap();
    finish(game, step);
}
#[test]
fn frenzied_fur_triggers_only_once_per_turn_and_can_retire_to_heal_at_ten_life() {
    let mut initial = position("BP06-089", "field");
    initial["players"]["P1"]["zones"]["field"]
        .as_array_mut()
        .unwrap()
        .extend([
            json!({"id":"ally","card":"one"}),
            json!({"id":"hurter","card":"hurter"}),
        ]);
    let mut game = game(&initial);
    lose_life(&mut game);
    trigger(&mut game);
    let first = game.projection(View::Referee).unwrap();
    assert_eq!(
        first["objects"]["ally"]["power"], 3_u8,
        "first life decrease buffs a chosen follower"
    );
    lose_life(&mut game);
    assert!(
        game.internal_pending_choice().unwrap().is_none(),
        "second decrease does not create another trigger this turn"
    );
    activate_card(&mut game, "BP06-089", 2);
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(
        state["P1"]["leader"]["life"], 10_u8,
        "retirement heals two after two life payments"
    );
    assert_eq!(
        state["P1"]["cemetery"],
        json!(["source"]),
        "the amulet is paid as a cost"
    );
}
