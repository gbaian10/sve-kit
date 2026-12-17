use super::*;

fn program(cost: &Value) -> WellFormedCardProgram {
    let mut tree = fanfare::expanded::tree().clone();
    let mut entry = tree["cards"]["BP08-038"]["abilities"][0].clone();
    entry.as_object_mut().unwrap().remove("fanfare");
    entry["activate"] = json!({"quick":true,"cost":cost,"targets":[{
        "bind":"chosen","from":{"who":"self","zone":"field","kind":"follower","acted":false},"n":1_u8
    }],"do":[{"draw":{"n":1_u8}}]});
    let meta = tree["cards"]["BP08-038"]["meta"].clone();
    tree["cards"] = json!({"unit-follower":{"meta":meta,"abilities":[entry]}});
    lowerer()
        .lower(&tree)
        .unwrap()
        .remove("unit-follower")
        .unwrap()
}

fn reject(raw: CardProgram, expected: &str, number: &str) {
    let typed = WellFormedCardProgram::check(raw).unwrap();
    let mut game = Game::new(
        catalog(),
        &setup(1, json!([])),
        &Value::Null,
        &Value::Null,
        "quick-public-closed",
    )
    .unwrap();
    let error = game.load_internal_card(number, &typed).unwrap_err();
    assert!(
        error.to_string().contains(expected),
        "expected {expected}: {error}"
    );
}

fn single() -> CardProgram {
    program(&json!({"banish":{"sel":{"who":"self","zone":"field"},"n":1_u8}}))
        .card()
        .clone()
}

fn material(play: &mut PlaySpec) -> &mut Decision {
    play.parameters
        .iter_mut()
        .find(|d| {
            matches!(
                d.kind,
                DecisionKind::PlayParameter {
                    slot: PlaySlot::CostMaterials,
                    ..
                }
            )
        })
        .unwrap()
}

#[test]
fn quick_public_materials_still_reject_other_zones_variable_counts_unions_and_groups() {
    for (cost, expected) in [
        (
            json!({"banish":{"sel":{"who":"self","zone":"cemetery"},"n":1_u8}}),
            "fixed own field or EX Quick materials",
        ),
        (
            json!({"banish":{"sel":{"who":"self","zone":["field","ex"]},"n":1_u8}}),
            "fixed own field or EX Quick materials",
        ),
        (
            json!({"banish":{"sel":{"who":"self","zone":"field"},"any":true}}),
            "fixed own field or EX Quick materials",
        ),
    ] {
        reject(program(&cost).card().clone(), expected, "unit-follower");
    }
    for variant in ["opponent", "hand", "upto"] {
        let mut raw = single();
        let decision = material(raw.abilities[0].node.play.as_mut().unwrap());
        let ChoiceDomain::Objects { constraint, .. } = &mut decision.domain else {
            panic!("checked public material fixture shape")
        };
        let Selector::Zone { players, zone, .. } = &mut constraint.groups[0].selector else {
            panic!("checked public material fixture shape")
        };
        let expected = match variant {
            "opponent" => {
                players.relation = PlayerRelation::Opponents;
                "public material selector"
            }
            "hand" => {
                *zone = ZoneKind::Hand;
                "public material selector"
            }
            _ => {
                constraint.cardinality.minimum = Nat(0);
                constraint.cardinality.maximum = Some(Nat(1));
                constraint.groups[0].cardinality = constraint.cardinality;
                "strict single material group"
            }
        };
        if variant == "hand" {
            let error = WellFormedCardProgram::check(raw).unwrap_err();
            assert_eq!(
                error.ir_path,
                "/abilities/0/play/parameters/1/domain/groups/0"
            );
            assert_eq!(error.reason, WellFormedReason::UnsupportedShape);
        } else {
            reject(raw, expected, "unit-follower");
        }
    }
    let mut raw = single();
    let mut second = material(raw.abilities[0].node.play.as_mut().unwrap()).clone();
    second.id = DecisionId(900);
    let ChoiceDomain::Objects {
        binding,
        constraint,
        ..
    } = &mut second.domain
    else {
        panic!("checked public material fixture shape")
    };
    *binding = Binding::new(900, raw.abilities[0].node.scope);
    let Selector::Zone {
        binding: candidate, ..
    } = &mut constraint.groups[0].selector
    else {
        panic!("checked public material fixture shape")
    };
    *candidate = Binding::new(901, ScopeId(901));
    raw.abilities[0]
        .node
        .play
        .as_mut()
        .unwrap()
        .parameters
        .push(second);
    reject(raw, "one public material group", "unit-follower");
}

#[test]
fn quick_spell_still_rejects_public_cost_materials() {
    let mut raw = card(vec![play::spell(vec![draw(1, 1)]), quick::permit()])
        .card()
        .clone();
    let mut baseline = single();
    let mut parameter = material(baseline.abilities[0].node.play.as_mut().unwrap()).clone();
    let ChoiceDomain::Objects { binding, .. } = &mut parameter.domain else {
        panic!("checked public material fixture shape")
    };
    *binding = Binding::new(900, raw.abilities[0].node.scope);
    parameter.id = DecisionId(900);
    raw.abilities[0]
        .node
        .play
        .as_mut()
        .unwrap()
        .parameters
        .push(parameter);
    reject(raw, "material fee Quick Spell preflight", "unit-spell");
}
