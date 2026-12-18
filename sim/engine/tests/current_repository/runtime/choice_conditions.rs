use super::*;
use std::{fs::read_to_string, path::PathBuf};
use sve_engine::game::internal::DecisionView;

const CONTROLS: [(&str, &str, &str, &[&str]); 13] = [
    ("cute", "フォロワー", "ニュートラル", &["キュート"]),
    ("cool", "フォロワー", "ニュートラル", &["クール"]),
    ("passion", "フォロワー", "ニュートラル", &["パッション"]),
    ("hachigoku", "スペル", "ニュートラル", &["八獄"]),
    ("arcana", "フォロワー", "ニュートラル", &["アルカナ"]),
    ("banquet", "フォロワー", "ニュートラル", &["宴楽"]),
    ("banquet-amulet", "アミュレット", "ニュートラル", &["宴楽"]),
    ("royal-follower", "フォロワー", "ロイヤル", &["兵士"]),
    ("royal-spell", "スペル", "ロイヤル", &["兵士"]),
    ("elf-follower", "フォロワー", "エルフ", &["死者"]),
    ("elf-spell", "スペル", "エルフ", &["死者"]),
    ("plain-follower", "フォロワー", "ニュートラル", &["兵士"]),
    ("plain-spell", "スペル", "ニュートラル", &["兵士"]),
];

fn prepared() -> &'static SelectedEffects {
    static READY: OnceLock<SelectedEffects> = OnceLock::new();
    READY.get_or_init(|| {
        let (mut snapshot, keywords, mut input) = inputs().clone();
        for (number, kind, class, traits) in CONTROLS {
            let follower = kind == "フォロワー";
            snapshot.push_str(&json!({"number":number,"faces":[{
                "name":number,"card_class":class,"card_type":kind,
                "traits":traits,"cost":"1","power":if follower {"1"} else {"-"},
                "hp":if follower {"9"} else {"-"},"text":null,"sections":[]
            }]}).to_string());
            snapshot.push('\n');
            input["documents"].as_array_mut().unwrap().push(json!([
                format!("{number}.yaml"),
                json!({"format":1_u8,"kind":"fixture_cards","cards":{number:{"status":"complete"}}}).to_string()
            ]));
        }
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../authored/rules/engine/index.yaml");
        let mut rules:Value = serde_saphyr::from_str(&read_to_string(path).unwrap()).unwrap();
        rules["input"] = rule_fixtures::rules(&snapshot,json!([]),json!([]))["input"].clone();
        repository::select_with_rules(&snapshot,&keywords,&input,&rules.to_string(),).unwrap()
    })
}

pub(super) fn fixture(initial: &Value) -> Game {
    let mut game = Game::from_selected_effects(
        prepared().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "choice-conditions",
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

pub(super) fn position(number: &str, seat: &str) -> Value {
    let mut initial = draw_position();
    initial["turn"]["active"] = json!(seat);
    initial["players"][seat]["leader"]["life"] = json!(10_u8);
    initial["players"][seat]["zones"]["hand"] = json!([{"id":"source","card":number}]);
    initial["players"][seat]["zones"]["deck"] = json!([
        {"id":"first","card":"plain-spell"},{"id":"second","card":"plain-spell"},
        {"id":"third","card":"plain-spell"}
    ]);
    initial
}

pub(super) fn enter(game: &mut Game, seat: &str) {
    let mut step = game
        .play_internal_card(
            "source",
            PlayerId {
                seat: seat_number(seat),
            },
        )
        .unwrap();
    if let CardPlay::Awaiting(ward) = step {
        assert!(
            matches!(ward.domain, InputDomain::WardEntry { .. }),
            "only the printed Ward entry choice precedes the trigger"
        );
        step = game
            .answer_internal_card(ward.actor, ward.token, Answer::WardEntry(false))
            .unwrap();
    }
    assert!(
        matches!(step, CardPlay::Entered(_)),
        "the real card enters before its fanfare"
    );
}

pub(super) fn trigger(game: &mut Game) -> CardPlay {
    let question = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &question.domain else {
        panic!("printed pending")
    };
    assert_eq!(options.len(), 1, "only this printed ability is pending");
    game.answer_internal_card(
        question.actor,
        question.token,
        Answer::Pending(options[0].handle),
    )
    .unwrap()
}

pub(super) fn awaiting(step: CardPlay) -> DecisionView {
    let CardPlay::Awaiting(question) = step else {
        panic!("expected payment")
    };
    question
}

#[test]
fn cp02_056_and_p44_use_actual_discarded_traits_once_each_even_when_zero_cards_are_paid() {
    for number in ["CP02-056", "CP02-P44"] {
        for selected in [
            vec![],
            vec!["cute"],
            vec!["cool"],
            vec!["passion"],
            vec!["cute", "cool", "passion"],
        ] {
            let mut initial = position(number, "P1");
            initial["players"]["P1"]["zones"]["hand"]
                .as_array_mut()
                .unwrap()
                .extend([
                    json!({"id":"cute-payment","card":"cute"}),
                    json!({"id":"cool-payment","card":"cool"}),
                    json!({"id":"passion-payment","card":"passion"}),
                ]);
            let mut game = fixture(&initial);
            enter(&mut game, "P1");
            let pending = game.internal_pending_choice().unwrap().unwrap();
            let InputDomain::Pending(options) = &pending.domain else {
                panic!("two fanfares")
            };
            assert_eq!(options.len(), 2);
            let first = options
                .iter()
                .find(|option| option.line == 1)
                .unwrap()
                .handle;
            let mut payment = awaiting(
                game.answer_internal_card(pending.actor, pending.token, Answer::Pending(first))
                    .unwrap(),
            );
            if matches!(payment.domain, InputDomain::OptionalCost) {
                payment = awaiting(
                    game.answer_internal_card(
                        payment.actor,
                        payment.token,
                        Answer::OptionalCost(true),
                    )
                    .unwrap(),
                );
            }
            let InputDomain::CostMaterials(domain) = &payment.domain else {
                panic!("up-to-three hand cost")
            };
            assert_eq!(domain.cardinality.minimum, Nat(0));
            assert_eq!(domain.cardinality.maximum, Some(Nat(3)));
            let handles = domain
                .members
                .iter()
                .filter(|member| selected.contains(&member.card.as_deref().unwrap()))
                .map(|member| member.handle)
                .collect();
            resolved(
                game.answer_internal_card(
                    payment.actor,
                    payment.token,
                    Answer::CostMaterials(handles),
                )
                .unwrap(),
            );
            let state = game.projection(View::Referee).unwrap();
            assert_eq!(
                state["P1"]["cemetery"].as_array().unwrap().len(),
                selected.len()
            );
            assert_eq!(
                state["P1"]["leader"]["life"],
                if selected.contains(&"cute") {
                    12_u8
                } else {
                    10
                }
            );
            assert_eq!(
                state["P2"]["leader"]["life"],
                if selected.contains(&"passion") {
                    18_u8
                } else {
                    20
                }
            );
            let expected = 3 - selected.len() + usize::from(selected.contains(&"cool"));
            assert_eq!(state["P1"]["hand"].as_array().unwrap().len(), expected);
            game.resume_internal_card().unwrap();
            resolved(trigger(&mut game));
            let after_second = game.projection(View::Referee).unwrap();
            assert_eq!(
                after_second["P1"]["hand"].as_array().unwrap().len(),
                expected + 2
            );
        }
    }
}
