use super::condition_query_batch3::Choices;
use super::*;
use core::iter::once;
const CHOICES: Choices = Choices {
    reverse_order: true,
    first_mode: false,
};

const CONTROLS: [(&str, &str, &[&str], u8); 2] = [
    ("plain", "普通の仲間", &[], 2),
    ("wilderness", "荒野の仲間", &["荒野"], 2),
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
        "condition-batch2",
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
#[track_caller]
fn vehicle(number: &str, keyword: &str, power: u8, hp: u8) {
    for wilderness in [false, true] {
        let card = if wilderness { "wilderness" } else { "plain" };
        let mut state = position(number, "field");
        state["players"]["P1"]["zones"]["field"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"ally","card":card}));
        let mut game = fixture(&state);
        let p = game
            .activate_internal_card("source", AbilityId(1), PlayerId { seat: 1 })
            .unwrap();
        resolved(CHOICES.finish(&mut game, p, &[card]));
        let v = game.projection(View::Referee).unwrap();
        assert_eq!(
            v["objects"]["ally"]["power"],
            if wilderness { power } else { 3 },
            "only the selected wilderness follower receives the power bonus"
        );
        assert_eq!(
            v["objects"]["ally"]["hp"],
            if wilderness { hp } else { 6 },
            "only the selected wilderness follower receives the health bonus"
        );
        assert!(
            v["objects"]["ally"]["keywords"]
                .as_array()
                .unwrap()
                .contains(&json!(keyword)),
            "the granted keyword applies to either selected follower"
        );
        assert!(
            v["objects"].get("source").is_none(),
            "sacrificed token disappears"
        );
    }
}
#[test]
fn bp11_p33_grants_ward_before_the_selected_wilderness_health_bonus() {
    vehicle("BP11-P33", "守護", 3, 7);
}
fn start_trigger(g: &mut Game, number: &str) -> CardPlay {
    let q = g.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &q.domain else {
        panic!("printed trigger")
    };
    let handle = options.iter().find(|o| o.card == number).unwrap().handle;
    g.answer_internal_card(q.actor, q.token, Answer::Pending(handle))
        .unwrap()
}
#[test]
fn bp22_103_reads_printed_ward_on_private_deck_members() {
    let pool = ["BP01-086", "BP01-009", "BP01-071"];
    let mut initial = position("BP22-103", "hand");
    initial["players"]["P1"]["zones"]["deck"] = json!(
        pool.iter()
            .enumerate()
            .map(|(index, card)| json!({"id":format!("deck-{index}"),"card":card}))
            .chain(once(json!({"id":"tail","card":"plain"})))
            .collect::<Vec<_>>()
    );
    let mut game = fixture(&initial);
    let entry = game
        .play_internal_card("source", PlayerId { seat: 1 })
        .unwrap();
    assert!(
        matches!(CHOICES.finish(&mut game, entry, &[]), CardPlay::Entered(_)),
        "the real source enters before its observation fanfare"
    );
    let CardPlay::Awaiting(choice) = start_trigger(&mut game, "BP22-103") else {
        panic!("private Look choice")
    };
    let InputDomain::Targets(domain) = &choice.domain else {
        panic!("observed members")
    };
    assert!(
        game.internal_decision(View::P2).is_none(),
        "the opponent cannot read a private observation choice"
    );
    assert_eq!(
        domain.cardinality.minimum,
        Nat(0),
        "the printed observation permits declining"
    );
    assert_eq!(
        domain.cardinality.maximum,
        Some(Nat(1)),
        "the printed observation takes at most one card"
    );
    assert_eq!(
        domain
            .members
            .iter()
            .map(|member| member.card.as_deref().unwrap())
            .collect::<Vec<_>>(),
        ["BP01-086"],
        "the complete offered set matches the printed filters"
    );
    let handles = vec![domain.members[0].handle];
    let selected_play = game
        .answer_internal_card(choice.actor, choice.token, Answer::Targets(handles))
        .unwrap();
    resolved(CHOICES.finish(&mut game, selected_play, &[]));
    let view = game.projection(View::Referee).unwrap();
    assert_eq!(
        view["P1"]["hand"],
        json!(["deck-0"]),
        "the selected Ward follower reaches the hand"
    );
    assert_eq!(
        view["P1"]["deck"],
        json!(["tail", "deck-2", "deck-1"]),
        "the remaining cards go to the bottom in reverse order"
    );
}
