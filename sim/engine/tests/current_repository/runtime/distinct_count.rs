use super::*;

fn prepared() -> &'static SelectedEffects {
    static READY: OnceLock<SelectedEffects> = OnceLock::new();
    READY.get_or_init(|| {
        let (mut snapshot, keywords, mut input) = inputs().clone();
        for (number, name, class, kind, cost) in (0_u8..9)
            .map(|cost| {
                (
                    format!("distinct-{cost}"),
                    format!("name-{cost}"),
                    "エルフ",
                    "スペル",
                    cost,
                )
            })
            .chain([
                (
                    "distinct-alias".into(),
                    "name-0".into(),
                    "エルフ",
                    "スペル",
                    0,
                ),
                (
                    "distinct-same-cost".into(),
                    "another-name".into(),
                    "エルフ",
                    "スペル",
                    1,
                ),
                (
                    "distinct-class".into(),
                    "other-class".into(),
                    "ウィッチ",
                    "スペル",
                    9,
                ),
                (
                    "distinct-kind".into(),
                    "other-kind".into(),
                    "エルフ",
                    "フォロワー",
                    10,
                ),
            ])
        {
            let stat = if kind == "フォロワー" { "1" } else { "-" };
            snapshot.push_str(
                &json!({"number":number,"faces":[{
                    "name":name,"card_class":class,"card_type":kind,"traits":[],
                    "cost":cost.to_string(),"power":stat,"hp":stat,"text":null,"sections":[]
                }]})
                .to_string(),
            );
            snapshot.push('\n');
            let file = format!("{number}.yaml");
            let document = json!({"format":1_u8,"kind":"fixture_cards","cards":{
                number:{"status":"complete"}
            }});
            input["documents"]
                .as_array_mut()
                .unwrap()
                .push(json!([file, document.to_string()]));
        }
        repository::select(&snapshot, &keywords, &input).unwrap()
    })
}

pub(super) fn fixture(initial: &Value) -> Game {
    let mut game = Game::from_selected_effects(
        prepared().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "distinct-count",
    )
    .unwrap();
    let empty = WellFormedCardProgram::check(CardProgram {
        abilities: vec![],
        card_play_costs: vec![],
    })
    .unwrap();
    for number in (0_u8..9).map(|cost| format!("distinct-{cost}")).chain([
        "distinct-alias".into(),
        "distinct-same-cost".into(),
        "distinct-class".into(),
        "distinct-kind".into(),
    ]) {
        game.load_internal_card(&number, &empty).unwrap();
    }
    game
}

pub(super) fn position(card: &str, count: usize) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["leader"]["life"] = json!(10_u8);
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":card}]);
    initial["players"]["P1"]["zones"]["deck"] =
        json!([{"id":"top","card":"BP01-037"},{"id":"next","card":"BP01-037"}]);
    initial["players"]["P1"]["zones"]["cemetery"] = json!((0..count).map(|n|json!({"id":format!("grave-{n}"),"card":format!("distinct-{n}"),"state":{"cost":0_u8}})).collect::<Vec<_>>());
    initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"BP04-117"}]);
    initial["players"]["P2"]["zones"]["cemetery"] = json!([{"id":"foreign","card":"distinct-8"}]);
    initial
}

#[test]
fn bp09_007_distinct_names_filter_class_kind_zone_and_reprints_before_spell_cleanup() {
    for printing in ["BP09-007", "BP09-P03"] {
        for count in [4_usize, 5] {
            let mut initial = position(printing, count);
            initial["players"]["P1"]["zones"]["cemetery"]
                .as_array_mut()
                .unwrap()
                .extend([
                    json!({"id":"alias","card":"distinct-alias"}),
                    json!({"id":"wrong-class","card":"distinct-class"}),
                    json!({"id":"wrong-kind","card":"distinct-kind"}),
                ]);
            initial["players"]["P1"]["zones"]["ex"] = json!([{"id":"outside","card":"distinct-8"}]);
            initial["players"]["P1"]["zones"]["field"] = json!([{"id":"ally","card":"BP04-117"}]);
            let mut game = fixture(&initial);
            resolved(
                game.play_internal_card("source", PlayerId { seat: 1 })
                    .unwrap(),
            );
            let state = game.projection(View::Referee).unwrap();
            assert_eq!(
                state["objects"]["enemy"]["damage"],
                if count == 5 { 5_u8 } else { 3_u8 }
            );
            assert_eq!(state["objects"]["ally"]["damage"], 0_u8);
            assert_eq!(
                state["P2"]["leader"]["life"],
                if count == 5 { 18_u8 } else { 20_u8 },
                "R-0007 keeps the following leader damage inside the condition"
            );
            assert_eq!(
                state["P1"]["cemetery"].as_array().unwrap().last(),
                Some(&json!("source"))
            );
        }
    }
}
