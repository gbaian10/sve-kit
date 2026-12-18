use super::*;
use std::sync::LazyLock;

fn fixture(initial: &Value) -> Game {
    static SELECTED: LazyLock<SelectedEffects> = LazyLock::new(|| {
        let (mut snapshot, keywords, mut input) = inputs().clone();
        for (number, class, kind, traits) in [
            ("filter-elf", "エルフ", "フォロワー", vec![]),
            ("filter-bishop", "ビショップ", "フォロワー", vec![]),
            (
                "filter-amulet",
                "ニュートラル",
                "アミュレット・トークン",
                vec!["人形"],
            ),
            ("filter-doll", "ニュートラル", "フォロワー", vec!["人形"]),
        ] {
            snapshot.push_str(&json!({"number":number,"faces":[{
                "name":number,"card_class":class,"card_type":kind,"traits":traits,
                "cost":"0","power":if kind.contains("アミュレット") {"-"} else {"1"},"hp":if kind.contains("アミュレット") {"-"} else {"1"},"text":null,"sections":[]
            }]}).to_string());
            snapshot.push('\n');
            input["documents"].as_array_mut().unwrap().push(json!([
                format!("{number}.yaml"),
                json!({"format":1_u8,"kind":"fixture_cards",
                    "cards":{number:{"status":"complete"}}})
                .to_string()
            ]));
        }
        repository::select(&snapshot, &keywords, &input).unwrap()
    });
    let mut game = Game::from_selected_effects(
        SELECTED.clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "class-set-filter",
    )
    .unwrap();
    let empty = WellFormedCardProgram::check(CardProgram {
        abilities: vec![],
        card_play_costs: vec![],
    })
    .unwrap();
    for number in [
        "filter-elf",
        "filter-bishop",
        "filter-amulet",
        "filter-doll",
    ] {
        game.load_internal_card(number, &empty).unwrap();
    }
    game
}
fn accept(game: &mut Game, mut play: CardPlay) -> CardPlay {
    while let CardPlay::Awaiting(question) = &play {
        let answer = if matches!(question.domain, InputDomain::WardEntry { .. }) {
            Answer::WardEntry(false)
        } else {
            break;
        };
        play = game
            .answer_internal_card(question.actor, question.token, answer)
            .unwrap();
    }
    play
}
fn trigger(game: &mut Game, card: &str) -> CardPlay {
    let pending = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &pending.domain else {
        panic!("pending trigger")
    };
    let option = options.iter().find(|option| option.card == card).unwrap();
    game.answer_internal_card(pending.actor, pending.token, Answer::Pending(option.handle))
        .unwrap()
}
fn enter(game: &mut Game, card: &str) -> CardPlay {
    let play = game
        .play_internal_card("source", PlayerId { seat: 1 })
        .unwrap();
    assert!(
        matches!(accept(game, play), CardPlay::Entered(_)),
        "the printed follower enters before its trigger"
    );
    trigger(game, card)
}
#[test]
fn bp04_034_class_exists_includes_neutral_and_excludes_royal_and_opponents() {
    for eligible in [false, true] {
        let mut initial = draw_position();
        initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":"BP04-034"}]);
        initial["players"]["P1"]["zones"]["field"] =
            json!([{"id":"ally","card":if eligible{"BP04-117"}else{"BP01-037"}}]);
        initial["players"]["P2"]["zones"]["field"] = json!([{"id":"opponent","card":"BP04-117"}]);
        let mut game = fixture(&initial);
        let play = enter(&mut game, "BP04-034");
        resolved(play);
        let state = game.projection(View::Referee).unwrap();
        assert_eq!(
            state["objects"]["source"]["power"],
            5_u8 + u8::from(eligible)
        );
        assert_eq!(state["objects"]["source"]["hp"], 5_u8 + u8::from(eligible));
        assert_eq!(
            state["objects"]["source"]["keywords"]
                .as_array()
                .unwrap()
                .contains(&json!("突進")),
            eligible
        );
    }
}
