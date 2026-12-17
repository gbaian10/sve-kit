use super::*;

fn permission() -> Located<Ability> {
    let mut tree = equipment_played::tree(
        &json!({"static":{
            "zone":["hand","ex"],"while":{"awakened":true},
            "effects":[{"grant":{"on":"this","keywords":["quick"]}}]
        }}),
        "unit-spell",
    );
    tree["cards"]["unit-spell"]["abilities"][0]["line"] = json!(2_u8);
    let mut permission = lowerer()
        .lower(&tree)
        .unwrap()
        .remove("unit-spell")
        .unwrap()
        .card()
        .abilities[0]
        .clone();
    permission.node.id = AbilityId(2);
    permission.node.scope = ScopeId(2);
    permission
}

#[test]
fn a_quick_permission_condition_cannot_read_an_undefined_binding() {
    let mut located = permission();
    let Effect::Permission { condition, .. } = &mut located.node.declarations[0] else {
        panic!("Quick permission");
    };
    *condition = Expr::Bound(Binding::new(999, located.node.scope));
    let error = WellFormedCardProgram::check(CardProgram {
        abilities: vec![located],
        card_play_costs: vec![],
    })
    .unwrap_err();
    assert_eq!(error.reason, WellFormedReason::UnavailableBinding);
}
