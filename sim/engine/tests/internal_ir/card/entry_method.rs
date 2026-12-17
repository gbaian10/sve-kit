use super::*;

fn candidate(by: &str) -> Value {
    let mut tree = fanfare::expanded::tree().clone();
    let mut definition = tree["cards"]["BP08-038"].clone();
    let mut ability = definition["abilities"][0].clone();
    ability["fanfare"] = json!({"do":[{"if":{
        "cond":{"entered_by":{"ref":"this","by":by}},
        "then":[{"draw":{"n":1}}]
    }}]});
    definition["abilities"] = json!([ability]);
    tree["cards"] = json!({"unit-follower":definition});
    tree
}

#[test]
fn watching_another_entry_does_not_supply_the_holders_entry_method() {
    let mut candidate = candidate("ability");
    let entry = &mut candidate["cards"]["unit-follower"]["abilities"][0];
    let mut body = entry.as_object_mut().unwrap().remove("fanfare").unwrap();
    body["on"] = json!({"enter_field":{"who":"self","sel":{"kind":"follower"}}});
    entry["auto"] = body;
    lowerer().lower(&candidate).unwrap_err();
}

#[test]
fn a_valid_entry_reader_does_not_authorize_an_unhandled_event_reader_in_the_same_body() {
    let mut candidate = lowerer()
        .lower(&candidate("play"))
        .unwrap()
        .remove("unit-follower")
        .unwrap()
        .card()
        .clone();
    let TriggerCondition::Event {
        pattern: EventPattern::EnterField { binding, .. },
    } = &candidate.abilities[0].node.trigger.as_ref().unwrap().on
    else {
        panic!("Fanfare event");
    };
    let event = *binding;
    let Node::Control {
        control: Control::If { condition, .. },
    } = &mut candidate.abilities[0].node.body.as_mut().unwrap().steps[0].node
    else {
        panic!("entry condition");
    };
    *condition = Expr::Compute(Box::new(Predicate::And {
        predicates: vec![
            condition.clone(),
            Expr::Compute(Box::new(Predicate::PlayerEquals {
                left: Expr::Frozen(Box::new(PlayerFrozen::EnterFieldController { event })),
                right: Expr::Literal(PlayerRef::Controller {}),
            })),
        ],
    }));
    let checked = WellFormedCardProgram::check(candidate).unwrap();
    let mut game = Game::new(
        catalog(),
        &setup(1, json!([])),
        &Value::Null,
        &Value::Null,
        "closed-entry-reader-union",
    )
    .unwrap();
    let error = game
        .load_internal_card("unit-follower", &checked)
        .unwrap_err();
    assert!(format!("{error:?}").contains("read.event-field"));
}

fn retained_program() -> WellFormedCardProgram {
    let tree = equipment_played::tree(
        &json!({"evolve":{"cost":{"pp":1},
        "usable_if":{"entered_by":{"ref":"this","by":"ability"}}}}),
        "unit-follower",
    );
    let mut raw = lowerer()
        .lower(&tree)
        .unwrap()
        .remove("unit-follower")
        .unwrap()
        .card()
        .clone();
    raw.abilities.push(ability(
        9,
        vec![entry::enter(90, entry::own_zone(ZoneKind::Ex, 9))],
    ));
    raw.abilities.push(ability(
        10,
        vec![instruction(
            91,
            Action::Move {
                objects: entry::own_zone(ZoneKind::Field, 91),
                movement: MoveSpec {
                    to: MoveDestination::Owners {
                        zone: OwnerZone::Hand,
                    },
                    position: None,
                    order: None,
                    initial_posture: None,
                    entry_effects: vec![],
                },
                reason: MoveReason::Put,
            },
        )],
    ));
    WellFormedCardProgram::check(raw).unwrap()
}

#[test]
fn retained_entry_method_qualifies_later_evolution_and_replaces_old_generations() {
    for route in ["play", "ability", "replayed"] {
        let base = retained_program();
        let form = card(vec![]);
        let mut zones = json!({"P1":{"field":[{"id":"s","card":"unit-follower"}],
            "hand":[],"ex":[]}});
        zones["P1"][if route == "play" { "hand" } else { "ex" }] = json!([
            {"id":"incoming","card":"unit-follower","state":{"entered_by":"ability","entered_by_effect":true}}
        ]);
        let mut game = evolution::position_with_zones(1, &base, &form, true, &zones);
        if route == "play" {
            assert!(matches!(
                game.play_internal_card("incoming", PlayerId { seat: 1 })
                    .unwrap(),
                CardPlay::Entered(_)
            ));
        } else {
            resolved(
                game.activate_internal_card("s", AbilityId(9), PlayerId { seat: 1 })
                    .unwrap(),
            );
        }
        while game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
            game.resume_internal_card().unwrap();
        }
        if route == "replayed" {
            resolved(
                game.activate_internal_card("s", AbilityId(10), PlayerId { seat: 1 })
                    .unwrap(),
            );
            while game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
                game.resume_internal_card().unwrap();
            }
            assert!(matches!(
                game.play_internal_card("incoming", PlayerId { seat: 1 })
                    .unwrap(),
                CardPlay::Entered(_)
            ));
            while game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
                game.resume_internal_card().unwrap();
            }
        }
        if route == "ability" {
            play::next_turn(&mut game);
            play::next_turn(&mut game);
        }
        let before = game.projection(View::Referee).unwrap();
        let outcome = game
            .internal_rule_action(
                &json!({"do":"evolve","source":"incoming","evolve_card":"e","pay":{"pp":1}}),
            )
            .unwrap();
        assert_eq!(
            outcome.outcome,
            if route == "ability" {
                "resolved"
            } else {
                "cannot-evolve"
            }
        );
        if route != "ability" {
            assert_eq!(
                game.projection(View::Referee).unwrap(),
                before,
                "failed qualification changes no authority and ignores spoofed flags"
            );
        }
    }
}
