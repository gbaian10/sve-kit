use super::*;

const CONTROLS: [(&str, &str, &str, &str, &str, &str); 3] = [
    ("set-cheap", "外部１コスト", "フォロワー", "1", "1", "5"),
    ("set-expensive", "外部２コスト", "フォロワー", "2", "1", "5"),
    ("set-amulet", "外部護符", "アミュレット", "1", "-", "-"),
];

fn prepared() -> &'static SelectedEffects {
    static READY: OnceLock<SelectedEffects> = OnceLock::new();
    READY.get_or_init(|| {
        let (mut snapshot, keywords, mut input) = inputs().clone();
        for (number, name, kind, cost, power, hp) in CONTROLS {
            append(
                &mut snapshot,
                &mut input,
                number,
                &json!({
                    "name":name, "card_class":"ニュートラル", "card_type":kind, "traits":[],
                    "cost":cost, "power":power, "hp":hp, "text":null, "sections":[]
                }),
            );
        }
        repository::selection_with_rules_from(&snapshot, &keywords, &input)
    })
}
fn fixture(initial: &Value) -> Game {
    let mut game = Game::from_selected_effects(
        prepared().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "set-batch",
    )
    .unwrap();
    let empty = WellFormedCardProgram::check(CardProgram {
        abilities: vec![],
        card_play_costs: vec![],
    })
    .unwrap();
    for (number, ..) in CONTROLS {
        game.load_internal_card(number, &empty).unwrap();
    }
    game
}
fn choose(game: &mut Game, play: CardPlay, card: &str) -> CardPlay {
    let CardPlay::Awaiting(question) = play else {
        panic!("objects")
    };
    let (InputDomain::Targets(domain) | InputDomain::CostMaterials(domain)) = &question.domain
    else {
        panic!("objects domain")
    };
    let handle = domain
        .members
        .iter()
        .find(|member| member.card.as_deref() == Some(card))
        .unwrap()
        .handle;
    let answer = if matches!(question.domain, InputDomain::CostMaterials(_)) {
        Answer::CostMaterials(vec![handle])
    } else {
        Answer::Targets(vec![handle])
    };
    game.answer_internal_card(question.actor, question.token, answer)
        .unwrap()
}
#[track_caller]
fn cheap_buff(number: &str) {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":number}]);
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"cheap","card":"set-cheap","state":{"cost":9_u8}},{"id":"expensive","card":"set-expensive","state":{"cost":1_u8}},{"id":"amulet","card":"set-amulet"}]);
    initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"BP04-117"}]);
    let mut game = fixture(&initial);
    let play = game
        .play_internal_card("source", PlayerId { seat: 1 })
        .unwrap();
    resolved(choose(&mut game, play, "BP04-117"));
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(
        state["objects"]["enemy"]["damage"], 3_u8,
        "the declared enemy takes three damage"
    );
    assert_eq!(
        state["objects"]["cheap"]["power"], 2_u8,
        "printed one cost qualifies despite a changed effective cost"
    );
    assert_eq!(
        state["objects"]["expensive"]["power"], 1_u8,
        "printed two cost does not qualify despite a changed effective cost"
    );
    assert_eq!(
        state["P1"]["field"],
        json!(["cheap", "expensive", "amulet"]),
        "the amulet is not a follower recipient"
    );
}
#[test]
fn cp02_085_damages_its_target_and_buffs_only_original_cost_one_or_less_allies() {
    cheap_buff("CP02-085");
}
#[test]
fn pr_149_damages_its_target_and_buffs_only_original_cost_one_or_less_allies() {
    cheap_buff("PR-149");
}
