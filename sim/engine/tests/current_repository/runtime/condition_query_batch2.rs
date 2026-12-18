use super::*;
use core::iter::once;
use std::{fs::read_to_string, path::PathBuf};

const CONTROLS: [(&str, &str, &[&str], u8); 4] = [
    ("plain", "普通の仲間", &[], 2),
    ("evolution-BP11-077", "異形", &[], 1),
    ("wilderness", "荒野の仲間", &["荒野"], 2),
    ("horse", "ウマ娘の仲間", &["ウマ娘"], 2),
];
fn prepared() -> &'static SelectedEffects {
    static READY: OnceLock<SelectedEffects> = OnceLock::new();
    READY.get_or_init(|| {
        let(mut snapshot,keywords,mut input)=inputs().clone();
        for(number,name,traits,cost) in CONTROLS {
            snapshot.push_str(&json!({"number":number,"faces":[{"name":name,"card_class":"ニュートラル","card_type":"フォロワー","traits":traits,"cost":cost.to_string(),"power":"3","hp":"6","text":null,"sections":[]}]}).to_string());snapshot.push('\n');
            input["documents"].as_array_mut().unwrap().push(json!([format!("{number}.yaml"),json!({"format":1_u8,"kind":"fixture_cards","cards":{number:{"status":"complete"}}}).to_string()]));
        }
        let path=PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../authored/rules/engine/index.yaml");
        let mut rules:Value=serde_saphyr::from_str(&read_to_string(path).unwrap()).unwrap();
        rules["input"]=rule_fixtures::rules(&snapshot,json!([]),json!([]))["input"].clone();
        repository::select_with_rules(&snapshot,&keywords,&input,&rules.to_string(),).unwrap()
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
        // The external evolution producer receives its intrinsic program below.
        if number != "evolution-BP11-077" {
            game.load_internal_card(number, &empty).unwrap();
        }
    }
    let mut tree = expanded::tree().clone();
    tree["cards"] = json!({"evolution-BP11-077":tree["cards"]["synthetic-evolution"]});
    let program = lowerer()
        .lower(&tree)
        .unwrap()
        .remove("evolution-BP11-077")
        .unwrap();
    game.load_internal_card("evolution-BP11-077", &program)
        .unwrap();
    game
}
fn finish(game: &mut Game, mut play: CardPlay, targets: &[&str]) -> CardPlay {
    let mut next = targets.iter();
    while let CardPlay::Awaiting(q) = &play {
        let answer = match &q.domain {
            InputDomain::DeclareName(_) => panic!("unexpected card name declaration"),
            InputDomain::DiceReroll { .. } => panic!("unexpected fixture dice reroll"),
            InputDomain::WardEntry { .. } => Answer::WardEntry(false),
            InputDomain::OptionalCost => Answer::OptionalCost(true),
            InputDomain::CostMaterials(d) => Answer::CostMaterials(
                d.members
                    .iter()
                    .take(usize::try_from(d.cardinality.minimum.0).unwrap())
                    .map(|m| m.handle)
                    .collect(),
            ),
            InputDomain::Targets(d) if d.members.is_empty() && d.cardinality.minimum == Nat(0) => {
                Answer::Targets(vec![])
            }
            InputDomain::Targets(d) => {
                let Some(wanted) = next.next() else {
                    panic!("each target has an independent printed expectation")
                };
                let handle = d
                    .members
                    .iter()
                    .find(|m| m.card.as_deref() == Some(*wanted))
                    .unwrap()
                    .handle;
                Answer::Targets(vec![handle])
            }
            InputDomain::Order(cards) => {
                Answer::Order(cards.iter().rev().map(|c| c.handle).collect())
            }
            InputDomain::Abilities(_)
            | InputDomain::ResourceEntryPayment { .. }
            | InputDomain::Quick { .. }
            | InputDomain::BeforeDraw
            | InputDomain::Pending(_)
            | InputDomain::TriggerQuota(_)
            | InputDomain::Integer(_)
            | InputDomain::DamageReplacements(_)
            | InputDomain::DriveTrigger { .. }
            | InputDomain::Search(_)
            | InputDomain::SearchPartition(_)
            | InputDomain::Distribution(_)
            | InputDomain::SearchReplacement
            | InputDomain::TokenCapacity { .. }
            | InputDomain::Modes { .. } => panic!("unexpected printed question"),
        };
        play = game.answer_internal_card(q.actor, q.token, answer).unwrap();
    }
    assert!(
        next.next().is_none(),
        "every expected target question was asked"
    );
    play
}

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
        resolved(finish(&mut game, p, &[card]));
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
fn look_position(number: &str, pool: &[&str]) -> Value {
    let mut initial = position(
        number,
        if number == "BP02-003" {
            "field"
        } else {
            "hand"
        },
    );
    initial["players"]["P1"]["zones"]["deck"] = json!(
        pool.iter()
            .enumerate()
            .map(|(index, card)| json!({"id":format!("deck-{index}"),"card":card}))
            .chain(once(json!({"id":"tail","card":"plain"})))
            .collect::<Vec<_>>()
    );
    if number == "BP06-004" {
        initial["players"]["P1"]["zones"]["ex"] = json!([{"id":"fairy","card":"BP01-T02"}]);
    }
    if number == "BP03-070" {
        initial["players"]["P1"]["zones"]["hand"] = json!([]);
        initial["players"]["P1"]["zones"]["field"] = json!([{"id":"source","card":"BP03-069"}]);
        initial["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"form","card":number}]);
    }
    if number == "BP02-003" {
        initial["turn"]["active"] = json!("P2");
        initial["players"]["P2"]["zones"]["hand"] = json!([{"id":"execution","card":"BP01-169"}]);
    }
    initial
}
fn start_look(game: &mut Game, number: &str) -> CardPlay {
    if number == "BP02-003" {
        let destruction = game
            .play_internal_card("execution", PlayerId { seat: 2 })
            .unwrap();
        resolved(finish(game, destruction, &["BP02-003"]));
        game.resume_internal_card().unwrap();
    } else if number == "BP03-070" {
        // Its already admitted real base supplies the printed evolution cost.
        assert_eq!(
            game.internal_rule_action(
                &json!({"do":"evolve","source":"source","evolve_card":"form","pay":{"pp":1_u8}})
            )
            .unwrap()
            .outcome,
            "resolved",
            "the real base produces this evolution trigger"
        );
    } else {
        let entry = game
            .play_internal_card("source", PlayerId { seat: 1 })
            .unwrap();
        assert!(
            matches!(finish(game, entry, &[]), CardPlay::Entered(_)),
            "the real source enters before its observation fanfare"
        );
    }
    start_trigger(game, number)
}
fn pay_look_costs(game: &mut Game, mut play: CardPlay) -> CardPlay {
    while let CardPlay::Awaiting(choice) = &play {
        let answer = if matches!(&choice.domain, InputDomain::OptionalCost) {
            Answer::OptionalCost(true)
        } else if let InputDomain::CostMaterials(materials) = &choice.domain {
            assert_eq!(
                materials.members.len(),
                1,
                "the real Fairy token is the sole payment material"
            );
            Answer::CostMaterials(vec![materials.members[0].handle])
        } else {
            break;
        };
        play = game
            .answer_internal_card(choice.actor, choice.token, answer)
            .unwrap();
    }
    play
}
fn assert_look_result(
    view: &Value,
    number: &str,
    pool: &[&str],
    chosen: Option<&str>,
    bottom: bool,
) {
    let chosen_index = chosen.map(|card| {
        pool.iter()
            .position(|candidate| *candidate == card)
            .unwrap()
    });
    assert_eq!(
        view["P1"]["hand"],
        json!(
            chosen_index
                .filter(|_| number != "BP02-003")
                .map(|index| vec![format!("deck-{index}")])
                .unwrap_or_default()
        ),
        "only a selected hand destination produces a hand card"
    );
    if number == "BP02-003" {
        let id = format!("deck-{}", chosen_index.unwrap());
        assert_eq!(
            view["P1"]["field"],
            json!([id]),
            "the selected Elf follower enters the field"
        );
        assert_eq!(
            view["P1"]["cemetery"],
            json!(["source"]),
            "the real Lastword source remains in the cemetery"
        );
    }
    let mut remaining = pool
        .iter()
        .enumerate()
        .filter(|(index, _)| Some(*index) != chosen_index)
        .map(|(index, _)| format!("deck-{index}"))
        .collect::<Vec<_>>();
    let expected = if bottom {
        remaining.reverse();
        let mut expected = vec!["tail".to_owned()];
        expected.extend(remaining);
        expected
    } else {
        remaining.push("tail".to_owned());
        remaining
    };
    assert_eq!(
        view["P1"]["deck"],
        json!(expected),
        "the remaining cards preserve the printed destination and chosen order"
    );
    if number == "BP06-004" {
        assert_eq!(
            view["P1"]["ex"],
            json!([]),
            "the Fairy token leaves EX as payment"
        );
        assert!(
            view["objects"].get("fairy").is_none(),
            "the paid Fairy token disappears"
        );
    }
}
fn look(number: &str, pool: &[&str], eligible: &[&str], chosen: Option<&str>, bottom: bool) {
    let initial = look_position(number, pool);
    let mut game = fixture(&initial);
    let initial_play = start_look(&mut game, number);
    let CardPlay::Awaiting(choice) = pay_look_costs(&mut game, initial_play) else {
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
        eligible,
        "the complete offered set matches the printed filters"
    );
    let handles = chosen
        .map(|card| {
            vec![
                domain
                    .members
                    .iter()
                    .find(|member| member.card.as_deref() == Some(card))
                    .unwrap()
                    .handle,
            ]
        })
        .unwrap_or_default();
    let selected_play = game
        .answer_internal_card(choice.actor, choice.token, Answer::Targets(handles))
        .unwrap();
    resolved(finish(&mut game, selected_play, &[]));
    let view = game.projection(View::Referee).unwrap();
    assert_look_result(&view, number, pool, chosen, bottom);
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
    look(
        "BP22-103",
        &["BP01-086", "BP01-009", "BP01-071"],
        &["BP01-086"],
        Some("BP01-086"),
        true,
    );
}
