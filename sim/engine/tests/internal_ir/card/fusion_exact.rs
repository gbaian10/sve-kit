//! Fixed Fusion quantities use the existing material payment and carry path.
use super::*;
use sve_engine::game::internal::{DecisionView, InputDomain};

fn program(count: u64) -> WellFormedCardProgram {
    lowerer().lower(&evolution_linked_movement::tree(&[(
        "activate",
        json!({
            "fusion":{"sel":{"who":"self","zone":["hand","ex"],"trait":"財宝","orig_cost_ge":1},"n":count,"result":"paid"},
            "do":[
                {"draw":{"n":{"count":{"in":{"objects_of":"paid","view":"before"},"kind":"follower"}}}},
                {"counter":{"on":"this","name":"completed","delta":1}}
            ]
        }),
    )])).unwrap().remove("unit-follower").unwrap()
}

fn catalogue() -> Arc<Catalog> {
    let (snapshot, registry, document) = catalog_documents(&json!("1"));
    let snapshot = snapshot
        .lines()
        .map(|line| {
            let mut row: Value = serde_json::from_str(line).unwrap();
            if row["number"] == "unit-follower" || row["number"] == "unit-spell" {
                row["faces"][0]["traits"] = json!(["財宝"]);
            }
            if row["number"] == "unit-spell" {
                row["faces"][0]["cost"] = json!("0");
            }
            row.to_string()
        })
        .collect::<Vec<_>>()
        .join("\n");
    Arc::new(
        Catalog::from_fixture_documents(&snapshot, &registry, &[("unit.yaml".into(), document)])
            .unwrap(),
    )
}

fn position(
    program: &WellFormedCardProgram,
    seat: u32,
    hand: usize,
    ex: usize,
    full_ex: bool,
) -> Game {
    let actor = if seat == 1 { "P1" } else { "P2" };
    let mut initial = setup(seat, json!([]));
    initial["turn"]["active"] = json!(actor);
    initial["players"][actor]["zones"]["field"] = json!([]);
    let mut cards = vec![json!({"id":"source","card":"unit-follower"})];
    cards.extend((0..hand).map(|n| json!({"id":format!("h{n}"),"card":"unit-follower"})));
    initial["players"][actor]["zones"]["hand"] = json!(cards);
    let mut cards = (0..ex)
        .map(|n| json!({"id":format!("e{n}"),"card":"unit-follower"}))
        .collect::<Vec<_>>();
    if full_ex {
        cards.extend((ex..5).map(|n|json!({"id":format!("filler{n}"),"card":if n==4 {"unit-amulet"} else {"unit-spell"}})));
    }
    initial["players"][actor]["zones"]["ex"] = json!(cards);
    initial["players"][actor]["zones"]["deck"] = json!(
        (0..5)
            .map(|n| json!({"id":format!("d{n}"),"card":"unit-spell"}))
            .collect::<Vec<_>>()
    );
    let mut game = Game::new(
        catalogue(),
        &initial,
        &Value::Null,
        &Value::Null,
        "fixed-fusion",
    )
    .unwrap();
    game.load_internal_card("unit-follower", program).unwrap();
    for number in ["unit-spell", "unit-amulet"] {
        game.load_internal_card(number, &card(vec![])).unwrap();
    }
    game
}

fn question(game: &mut Game, program: &WellFormedCardProgram, seat: u32) -> DecisionView {
    let CardPlay::Awaiting(question) = game
        .activate_internal_card(
            "source",
            program.card().abilities[0].node.id,
            PlayerId { seat },
        )
        .unwrap()
    else {
        panic!("fixed Fusion material question")
    };
    question
}

#[test]
fn fixed_positive_fusion_quantities_pay_exactly_and_follow_source_both_seats() {
    for count in [2_u64, 3, 4] {
        let program = program(count);
        for seat in [1, 2] {
            let actor = if seat == 1 { "P1" } else { "P2" };
            let mut game = position(&program, seat, 1, usize::try_from(count - 1).unwrap(), true);
            let question = question(&mut game, &program, seat);
            let InputDomain::CostMaterials(domain) = &question.domain else {
                panic!("materials")
            };
            assert_eq!(
                domain.cardinality,
                Cardinality {
                    minimum: Nat(count),
                    maximum: Some(Nat(count))
                }
            );
            assert_eq!(
                domain.members.len(),
                usize::try_from(count).unwrap(),
                "the matching source, zero-cost Treasure and other-trait fillers are excluded"
            );
            assert!(
                game.internal_decision(if seat == 1 { View::P2 } else { View::P1 })
                    .is_none()
            );
            let result = resolved(
                game.answer_internal_card(
                    question.actor,
                    question.token,
                    Answer::CostMaterials(domain.members.iter().map(|m| m.handle).collect()),
                )
                .unwrap(),
            );
            assert!(result.progress.receipts.values().any(|outcome| matches!(outcome,InstructionOutcome::Payment {quantity,subjects,..} if quantity.unit==QuantityUnit::Cards && quantity.amount==Int(i64::try_from(count).unwrap()) && subjects.len()==usize::try_from(count).unwrap())));
            assert!(result.progress.facts.iter().any(|fact|matches!(fact,Fact::Fused(event) if event.materials.len()==usize::try_from(count).unwrap())));
            let state = game.projection(View::Referee).unwrap();
            assert_eq!(
                state[actor]["hand"].as_array().unwrap().len(),
                usize::try_from(count).unwrap()
            );
            assert_eq!(state["objects"]["source"]["counters"]["completed"], 1);
            assert_eq!(
                state[actor]["cemetery"].as_array().unwrap().len(),
                usize::try_from(count).unwrap()
            );
            assert!(game.internal_decision(View::Referee).is_none());
        }
    }
}
