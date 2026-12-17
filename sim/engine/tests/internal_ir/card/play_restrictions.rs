use super::*;

fn tree(condition: &Value) -> Value {
    let mut tree = fanfare::expanded::tree().clone();
    let mut seed = tree["cards"]["BP01-041"].clone();
    let mut header = seed["abilities"][0].clone();
    header.as_object_mut().unwrap().remove("activate");
    header["line"] = json!(2);
    header["play"] = json!({"cannot_if":condition});
    seed["abilities"] = json!([header]);
    tree["cards"] = json!({"unit-spell":seed});
    tree
}

fn restriction(condition: &Value) -> Located<Ability> {
    let mut expanded = tree(condition);
    let mut spell = expanded["cards"]["unit-spell"]["abilities"][0].clone();
    spell["play"] = json!({"cannot_if":{"my_turn":true}});
    expanded["cards"]["unit-spell"]["abilities"]
        .as_array_mut()
        .unwrap()
        .insert(0, spell);
    let lowered = lowerer().lower(&expanded).unwrap();
    lowered["unit-spell"].card().abilities[1].clone()
}

#[test]
fn printed_play_restrictions_reject_other_conditions_and_forged_permissions_atomically() {
    for condition in [
        json!({"opp_turn":true}),
        json!({"in_zone":{"ref":"this","zone":"evolve_deck"}}),
        json!({"in_zone":{"ref":"target","zone":"ex"}}),
        json!({"all":[{"my_turn":false}]}),
    ] {
        lowerer().lower(&tree(&condition)).unwrap_err();
    }
    let valid = restriction(&json!({"my_turn":true}));
    for variant in 0..5 {
        let mut forged = valid.clone();
        match variant {
            0 => forged.node.active_zones = vec![ZoneKind::Field],
            1 => forged.node.source.controller = PlayerRef::Active {},
            2 => {
                forged.node.source.holder = ObjectOperand::Bound {
                    binding: Binding::new(1, ScopeId(3)),
                }
            }
            3 => {
                let Effect::Permission { polarity, .. } = &mut forged.node.declarations[0] else {
                    panic!("permission");
                };
                *polarity = Polarity::Allow;
            }
            _ => {
                let Effect::Permission { rule, .. } = &mut forged.node.declarations[0] else {
                    panic!("permission");
                };
                *rule = RuleId(1232);
            }
        }
        let program = CardProgram {
            abilities: vec![play::spell(vec![]), forged],
            card_play_costs: vec![],
        };
        if let Ok(checked) = WellFormedCardProgram::check(program) {
            let mut game = play::position(&card(vec![play::spell(vec![])]), "hand", 0);
            let before = format!("{game:?}");
            game.load_internal_card("unit-spell", &checked).unwrap_err();
            assert_eq!(format!("{game:?}"), before);
        }
    }
}

#[test]
fn printed_play_restrictions_evaluate_nested_public_conditions_and_reject_unknown_reads() {
    let condition = json!({"all":[{"not":{"awakened":true}}, {"cmp":{"left":{"count":{"who":"self","zone":"field","kind":"follower"}},"op":"le","right":2}}]});
    let program = card(vec![play::spell(vec![]), restriction(&condition)]);
    let mut game = play::position(&program, "hand", 0);
    let before = format!("{game:?}");
    game.play_internal_card("s", PlayerId { seat: 1 })
        .unwrap_err();
    assert_eq!(format!("{game:?}"), before);
    for condition in [
        json!({"cmp":{"left":{"count":{"who":"self","zone":"hand","class":"ロイヤル"}},"op":"le","right":2}}),
        json!({"did":"later-move"}),
    ] {
        lowerer().lower(&tree(&condition)).unwrap_err();
    }
    let mut forged = restriction(&json!({"awakened":true}));
    let Effect::Permission { condition, .. } = &mut forged.node.declarations[0] else {
        panic!("permission");
    };
    *condition = Expr::Compute(Box::new(Predicate::CompareInt {
        left: Expr::Bound(Binding::new(999, forged.node.scope)),
        comparison: Comparison::Equal,
        right: Expr::Literal(Int(1)),
    }));
    WellFormedCardProgram::check(CardProgram {
        abilities: vec![play::spell(vec![]), forged],
        card_play_costs: vec![],
    })
    .unwrap_err();
}

#[test]
fn conditional_cemetery_play_permission_lowers_to_a_source_allow_rule() {
    let mut expanded = tree(&json!({"my_turn":true}));
    expanded["cards"]["unit-spell"]["abilities"][0]["play"] = json!({
        "playable_from": {
            "zone":"cemetery",
            "if":{"cmp":{
                "left":{"history_count":{"event":"played","window":"this_turn","who":"self"}},
                "op":"ge", "right":3_u8
            }}
        }
    });
    let programs = lowerer().lower(&expanded).unwrap();
    let ability = &programs["unit-spell"].card().abilities[0].node;
    assert_eq!(ability.active_zones, vec![ZoneKind::Cemetery]);
    let [Effect::Permission { polarity, .. }] = ability.declarations.as_slice() else {
        panic!("one native play permission")
    };
    assert_eq!(*polarity, Polarity::Allow);
}

#[test]
fn cemetery_permission_rejects_unneeded_origins_unconditional_and_mixed_play_modifiers() {
    for permission in [
        json!("cemetery"),
        json!({"zone":["cemetery"],"if":{"my_turn":true}}),
        json!({"zone":"ex","if":{"my_turn":true}}),
        json!({"zone":"hand","if":{"my_turn":true}}),
        json!({"zone":"deck","if":{"my_turn":true}}),
    ] {
        let mut expanded = tree(&json!({"my_turn":true}));
        expanded["cards"]["unit-spell"]["abilities"][0]["play"] =
            json!({"playable_from":permission});
        lowerer().lower(&expanded).unwrap_err();
    }
    for extra in [
        json!({"cannot_if":{"my_turn":true}}),
        json!({"cost_delta":-1_i8}),
        json!({"define":{"x":1_u8}}),
    ] {
        let mut expanded = tree(&json!({"my_turn":true}));
        let mut play = json!({"playable_from":{"zone":"cemetery","if":{"my_turn":true}}});
        play.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        expanded["cards"]["unit-spell"]["abilities"][0]["play"] = play;
        lowerer().lower(&expanded).unwrap_err();
    }
}
