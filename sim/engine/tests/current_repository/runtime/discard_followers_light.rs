use super::event_cemetery::finish_checks;
use super::*;

const MANA: [&str; 2] = ["BP09-038", "BP09-P11"];
const VEDD: [&str; 2] = ["BP18-079", "BP18-SL19"];

fn game(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "printed-discard-followers",
    )
    .unwrap()
}
fn position(number: &str) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":number}]);
    initial["players"]["P1"]["zones"]["deck"] = json!([
        {"id":"draw0","card":"BP01-171"},{"id":"draw1","card":"BP01-171"},{"id":"draw2","card":"BP01-171"}
    ]);
    initial
}
fn pending(board: &mut Game, number: &str, line: u64) -> CardPlay {
    finish_checks(board);
    let q = board.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &q.domain else {
        panic!("printed pending occurrence")
    };
    let entry = options
        .iter()
        .find(|entry| entry.card == number && entry.line == line)
        .unwrap();
    board
        .answer_internal_card(q.actor, q.token, Answer::Pending(entry.handle))
        .unwrap()
}
fn finish(board: &mut Game, mut play: CardPlay, wanted: Option<&str>, accept: bool) {
    while let CardPlay::Awaiting(q) = play {
        let answer = match &q.domain {
            InputDomain::DeclareName(_) => panic!("unexpected card name declaration"),
            InputDomain::DiceReroll { .. } => panic!("unexpected fixture dice reroll"),
            InputDomain::OptionalCost => Answer::OptionalCost(accept),
            InputDomain::CostMaterials(domain) => {
                if let Some(card) = wanted {
                    assert!(
                        domain
                            .members
                            .iter()
                            .all(|m| m.card.as_deref() == Some(card)),
                        "the printed material filter excludes the wrong trait or original cost"
                    );
                }
                Answer::CostMaterials(
                    domain
                        .members
                        .iter()
                        .filter(|m| wanted.is_none_or(|card| m.card.as_deref() == Some(card)))
                        .take(usize::try_from(domain.cardinality.minimum.0).unwrap())
                        .map(|m| m.handle)
                        .collect(),
                )
            }
            InputDomain::Targets(domain) => Answer::Targets(
                domain
                    .members
                    .iter()
                    .filter(|m| {
                        wanted.is_none_or(|card| {
                            if card == "leader" {
                                m.card.is_none()
                            } else {
                                m.card.as_deref() == Some(card)
                            }
                        })
                    })
                    .take(usize::try_from(domain.cardinality.minimum.0).unwrap())
                    .map(|m| m.handle)
                    .collect(),
            ),
            InputDomain::Modes { modes, .. } => Answer::Modes(vec![modes[0]]),
            InputDomain::WardEntry { .. } => Answer::WardEntry(false),
            InputDomain::Integer(_) => Answer::Integer(Nat(u64::from(accept))),
            InputDomain::Abilities(_)
            | InputDomain::ResourceEntryPayment { .. }
            | InputDomain::Quick { .. }
            | InputDomain::BeforeDraw
            | InputDomain::Pending(_)
            | InputDomain::TriggerQuota(_)
            | InputDomain::Order(_)
            | InputDomain::DamageReplacements(_)
            | InputDomain::DriveTrigger { .. }
            | InputDomain::Search(_)
            | InputDomain::SearchPartition(_)
            | InputDomain::Distribution(_)
            | InputDomain::SearchReplacement
            | InputDomain::TokenCapacity { .. } => {
                panic!("unexpected complete printed choice: {:?}", q.domain)
            }
        };
        play = board
            .answer_internal_card(q.actor, q.token, answer)
            .unwrap();
    }
    assert!(
        matches!(play, CardPlay::Resolved(_) | CardPlay::Entered(_)),
        "the complete printed play either enters or finishes its ability body"
    );
    finish_checks(board);
}
fn keyword(view: &Value, id: &str, name: &str) -> bool {
    view["objects"][id]["keywords"]
        .as_array()
        .unwrap()
        .contains(&json!(name))
}

#[test]
fn mana_both_real_evolution_faces_require_five_cemetery_academy_cards() {
    for number in MANA {
        for count in [4_u8, 5_u8] {
            for face in [0_u8, 1_u8] {
                let mut initial = position(number);
                initial["players"]["P1"]["zones"]["hand"] = json!([]);
                initial["players"]["P1"]["zones"]["field"] = json!([{"id":"source","card":number}]);
                initial["players"]["P1"]["zones"]["evolve_deck"] =
                    json!([{"id":"form","card":"BP09-039"}]);
                initial["players"]["P1"]["zones"]["cemetery"]=json!((0..count).map(|n|
                    json!({"id":format!("academy{n}"),"card":if n==4 {"BP16-045"} else {"BP02-046"}})
                ).collect::<Vec<_>>());
                let mut board = game(&initial);
                let before = board.projection(View::Referee).unwrap();
                let definition = selection().current[number]
                    .program
                    .card()
                    .abilities[0]
                    .node
                    .id
                    .0;
                let result=board.internal_rule_action(&json!({"do":"evolve","source":"source","evolve_card":"form","definition":definition,"face":face,"pay":{"pp":2_u8}})).unwrap();
                assert_eq!(
                    result.outcome,
                    if count == 5 {
                        "resolved"
                    } else {
                        "cannot-evolve"
                    },
                    "both explicit named faces share the printed Academy threshold"
                );
                if count == 4 {
                    assert_eq!(
                        board.projection(View::Referee).unwrap(),
                        before,
                        "unavailable evolution spends no resource or object"
                    );
                    continue;
                }
                let pending_play = pending(&mut board, "BP09-039", 2);
                finish(&mut board, pending_play, None, true);
                let after = board.projection(View::Referee).unwrap();
                assert_eq!(
                    after["P1"]["pp"]["current"], 8_u8,
                    "either named evolution pays the printed two PP"
                );
                assert_eq!(
                    after["objects"]["source"]["name"],
                    if face == 0 {
                        "マナリアの白竜"
                    } else {
                        "マナリアの黒竜"
                    },
                    "the selected real face determines the evolution"
                );
                assert!(
                    keyword(
                        &after,
                        "source",
                        if face == 0 { "守護" } else { "指定攻撃" }
                    ),
                    "the true evolved face retains its keyword"
                );
                assert_eq!(
                    after["P1"]["leader"]["life"],
                    if face == 0 { 23_u8 } else { 20_u8 },
                    "the white face's complete evolution heal resolves"
                );
                assert_eq!(
                    after["P2"]["leader"]["life"],
                    if face == 1 { 17_u8 } else { 20_u8 },
                    "the black face's complete evolution damage resolves"
                );
            }
        }
    }
}

#[test]
fn vedd_filters_original_cost_and_uses_the_tenth_real_cemetery_card_before_its_once_per_turn_damage()
 {
    for number in VEDD {
        for count in [8_u8, 9_u8] {
            for leader in [false, true] {
                let mut initial = position(number);
                initial["players"]["P1"]["zones"]["hand"]
                    .as_array_mut()
                    .unwrap()
                    .extend([
                        json!({"id":"material","card":"BP01-018","state":{"cost":99_u8}}),
                        json!({"id":"wrong","card":"BP01-171","state":{"cost":2_u8}}),
                    ]);
                initial["players"]["P1"]["zones"]["cemetery"] = json!(
                    (0..count)
                        .map(|n| json!({"id":format!("old{n}"),"card":"BP01-018"}))
                        .collect::<Vec<_>>()
                );
                initial["players"]["P2"]["zones"]["field"] = json!([
                    {"id":"enemy","card":"BP01-171","state":{"hp":10_u8,"max_hp":10_u8}}
                ]);
                let mut board = game(&initial);
                let entry_play = board
                    .play_internal_card("source", PlayerId { seat: 1 })
                    .unwrap();
                finish(&mut board, entry_play, None, true);
                let pending_play = pending(&mut board, number, 1);
                finish(&mut board, pending_play, Some("BP01-018"), true);
                let paid = board.projection(View::Referee).unwrap();
                assert!(
                    paid["P1"]["hand"]
                        .as_array()
                        .unwrap()
                        .contains(&json!("draw0")),
                    "the actual original-two discard enables the Fanfare draw"
                );
                assert!(
                    paid["P1"]["hand"]
                        .as_array()
                        .unwrap()
                        .contains(&json!("wrong")),
                    "effective cost two does not satisfy original cost two"
                );
                let ability = board
                    .internal_activated_sources("source")
                    .unwrap()
                    .remove(0);
                let before = format!("{board:?}");
                let activation = board.activate_internal_card_instance(
                    "source",
                    ability.instance,
                    PlayerId { seat: 1 },
                );
                if count == 8 {
                    activation.unwrap_err();
                    assert_eq!(
                        format!("{board:?}"),
                        before,
                        "nine matching cemetery cards cannot activate and spend nothing"
                    );
                    continue;
                }
                finish(
                    &mut board,
                    activation.unwrap(),
                    Some(if leader { "leader" } else { "BP01-171" }),
                    true,
                );
                let after = board.projection(View::Referee).unwrap();
                assert_eq!(
                    after["P1"]["pp"]["current"], 8_u8,
                    "the activated ability's printed PP cost is zero"
                );
                assert_eq!(
                    after["P2"]["leader"]["life"],
                    if leader { 17_u8 } else { 20_u8 },
                    "the selected opposing leader receives exactly three"
                );
                assert_eq!(
                    after["objects"]["enemy"]["hp"],
                    if leader { 10_u8 } else { 7_u8 },
                    "the selected opposing follower receives exactly three"
                );
                let before_reuse = format!("{board:?}");
                board
                    .activate_internal_card_instance(
                        "source",
                        ability.instance,
                        PlayerId { seat: 1 },
                    )
                    .unwrap_err();
                assert_eq!(
                    format!("{board:?}"),
                    before_reuse,
                    "the complete real activation cannot be reused in the same turn"
                );
            }
        }
    }
}
