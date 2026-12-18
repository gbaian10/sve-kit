use super::event_cemetery::{finish_checks, move_material, position, prepared, resolve_event};
use super::*;

fn material_objects() -> Selector {
    let Action::Move { objects, .. } = move_material(ZoneKind::Field, OwnerZone::Cemetery) else {
        panic!("material selector")
    };
    objects
}

#[test]
fn tribunal_demon_and_evolved_hedgehog_observe_opposing_destruction() {
    for (cards, demon) in [(DEMON, true), (&["BP03-035"], false)] {
        for card in cards {
            let mut initial = position(card, "P1", "movement-unit", "P2", "field");
            initial["players"]["P1"]["leader"]["life"] = json!(10_u8);
            let mut game = prepared(
                &initial,
                Action::Destroy {
                    objects: material_objects(),
                },
            );
            let before = game.projection(View::Referee).unwrap();
            activate(&mut game, "P1");
            finish_checks(&mut game);
            resolve_event(&mut game, card, 1);
            let after = game.projection(View::Referee).unwrap();
            if demon {
                assert_eq!(after["P1"]["leader"]["life"], 11_u8);
                assert_eq!(
                    after["P2"]["leader"]["life"],
                    before["P2"]["leader"]["life"].as_u64().unwrap() - 1
                );
            } else {
                assert_eq!(
                    after["objects"]["source"]["power"],
                    before["objects"]["source"]["power"].as_u64().unwrap() + 1
                );
            }
        }
    }
}

const DEMON: &[&str] = &["BP01-106"];

#[test]
fn tribunal_demon_keeps_its_occurrence_after_simultaneous_destruction_and_uses_field_control() {
    for card in DEMON {
        for simultaneous in [false, true] {
            let mut objects = material_objects();
            if simultaneous {
                let Selector::Zone { predicate, .. } = &mut objects else {
                    panic!("field subjects")
                };
                let Expr::Compute(predicate) = predicate.as_mut() else {
                    panic!("material names")
                };
                let Predicate::NamesIntersect {
                    right: Expr::Literal(names),
                    ..
                } = predicate.as_mut()
                else {
                    panic!("named subjects")
                };
                names.push(CardName("裁きの悪魔".into()));
            }
            let mut initial = position(card, "P1", "movement-unit", "P2", "field");
            initial["players"]["P1"]["leader"]["life"] = json!(10_u8);
            initial["players"]["P2"]["zones"]["field"][1]["owner"] = json!("P1");
            let mut game = prepared(&initial, Action::Destroy { objects });
            let before = game.projection(View::Referee).unwrap()["P2"]["leader"]["life"]
                .as_u64()
                .unwrap();
            activate(&mut game, "P1");
            finish_checks(&mut game);
            resolve_event(&mut game, card, 1);
            let state = game.projection(View::Referee).unwrap();
            assert_eq!(state["P2"]["leader"]["life"], before - 1);
            assert_eq!(state["P1"]["leader"]["life"], 11_u8);
            assert!(
                state["P1"]["cemetery"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("material"))
            );
            assert_eq!(
                state["P1"]["field"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("source")),
                !simultaneous
            );
        }
    }
}
