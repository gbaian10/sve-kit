use super::*;

fn tree() -> Value {
    evolution_linked_movement::tree(&[(
        "activate",
        json!({
            "cost":{"reveal":{"sel":{"who":"self","zone":"hand","kind":"follower"},"n":1_u8,"result":"paid"}},
            "do":[{"search":{"sel":{"who":"self","zone":"deck","kind":"follower","name":{"same_as":{"objects_of":"paid","view":"before"}}},"n":1_u8,"to":"ex"}}]
        }),
    )])
}

#[test]
fn payment_names_reject_unknown_after_cross_ability_and_shadowed_references() {
    lowerer().lower(&tree()).unwrap();
    for case in 0_u8..4 {
        let mut input = tree();
        let ability = &mut input["cards"]["unit-follower"]["abilities"][0];
        if case == 0 {
            ability["activate"]["do"][0]["search"]["sel"]["name"]["same_as"]["objects_of"] =
                json!("unknown");
        } else if case == 1 {
            ability["activate"]["do"][0]["search"]["sel"]["name"]["same_as"]["view"] =
                json!("after");
        } else if case == 2 {
            let search = ability["activate"]["do"][0].clone();
            ability["activate"]["do"] = json!([
                {"look":{"bind":"paid","top":{"who":"self","n":1_u8}}},search
            ]);
        } else {
            let mut foreign = ability.clone();
            foreign["line"] = json!(2_u8);
            foreign["activate"]["cost"] = json!({"pp":0_u8});
            input["cards"]["unit-follower"]["abilities"]
                .as_array_mut()
                .unwrap()
                .push(foreign);
        }
        assert!(
            lowerer().lower(&input).is_err(),
            "only the current scope's paid-before names are readable, case {case}"
        );
    }
}

#[test]
fn raw_payment_name_reads_require_a_preceding_cost_and_before_snapshot() {
    let program = lowerer()
        .lower(&tree())
        .unwrap()
        .remove("unit-follower")
        .unwrap();
    for after in [false, true] {
        let mut raw = program.card().clone();
        let ability = &mut raw.abilities[0].node;
        if after {
            let Node::Instruction { instruction } =
                &mut ability.body.as_mut().unwrap().steps[0].node
            else {
                panic!("search instruction")
            };
            let Action::Search { filter, .. } = &mut instruction.action else {
                panic!("search predicate")
            };
            let Expr::Compute(and) = filter else {
                panic!("kind and same-name")
            };
            let Predicate::And { predicates } = and.as_mut() else {
                panic!("same-name conjunction")
            };
            let Expr::Compute(any) = &mut predicates[1] else {
                panic!("snapshot member match")
            };
            let Predicate::ReceiptAny { projection, .. } = any.as_mut() else {
                panic!("payment before predicate")
            };
            *projection = MemberProjection::After;
        } else {
            let CostSpec::Ordered { steps } = &mut ability.play.as_mut().unwrap().costs else {
                panic!("ordered reveal payment")
            };
            steps.clear();
        }
        assert!(
            WellFormedCardProgram::check(raw).is_err(),
            "cost provenance and before-only reads remain enforced"
        );
    }
}
