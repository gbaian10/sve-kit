use super::*;

fn tree(delta: i64) -> Value {
    let mut tree = next_damage::tree(json!({"cost":{"pp":0},"do":[
        {"apply":{"on":{"who":"opp","zone":"field","kind":"follower"},
            "effect":{"damage_mod":{"delta":delta}},"until":"turn"}}
    ]}));
    tree["cards"]["unit-follower"]["abilities"][0]["line"] = json!(1);
    tree
}

#[test]
fn object_increase_keeps_other_damage_modifier_shapes_closed() {
    let valid = tree(2);
    for (pointer, value) in [
        (
            "/cards/unit-follower/abilities/0/activate/do/0/apply/effect/damage_mod/delta",
            json!(-1),
        ),
        (
            "/cards/unit-follower/abilities/0/activate/do/0/apply/effect/damage_mod/delta",
            json!(0),
        ),
        (
            "/cards/unit-follower/abilities/0/activate/do/0/apply/until",
            json!("next_turn"),
        ),
    ] {
        let mut invalid = valid.clone();
        *invalid.pointer_mut(pointer).unwrap() = value;
        lowerer().lower(&invalid).unwrap_err();
    }
    for extra in [
        json!({"source":"this"}),
        json!({"kind":"ability"}),
        json!({"next_only":true}),
    ] {
        let mut invalid = valid.clone();
        invalid["cards"]["unit-follower"]["abilities"][0]["activate"]["do"][0]["apply"]["effect"]["damage_mod"]
            .as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        lowerer().lower(&invalid).unwrap_err();
    }
}
