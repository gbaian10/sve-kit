use super::*;

pub(super) fn lower(steps: &Value) -> WellFormedCardProgram {
    lowerer()
        .lower(&equipment_played::tree(
            &json!({"auto":{
                "on":{"enter_field":{"who":"opp","sel":{"kind":"follower"}}},
                "do":steps
            }}),
            "unit-amulet",
        ))
        .unwrap()
        .remove("unit-amulet")
        .unwrap()
}

fn paid_subject() -> WellFormedCardProgram {
    let program = lower(&json!([{"pay":{"cost":{"act_self":true},"do":[
        {"move":{"ref":"it","to":"cemetery"}},
        {"draw":{"n":1}},
        {"life":{"who":"self","delta":1}},
        {"if":{"cond":{"entered_from":{"ref":"it","from":"hand"}},"then":[{"life":{"who":"self","delta":1}}]}}
    ]}}]));
    let mut raw = program.card().clone();
    let Node::Control {
        control: Control::Pay { on_paid, .. },
    } = &mut raw.abilities[0].node.body.as_mut().unwrap().steps[0].node
    else {
        panic!("resolution payment")
    };
    let Node::Instruction { instruction: draw } = &on_paid.steps[1].node else {
        panic!("paid draw")
    };
    let receipt = draw.receipt;
    let Node::Instruction { instruction: life } = &mut on_paid.steps[2].node else {
        panic!("receipt consumer")
    };
    let Action::Life {
        change: NumericChange::Add { amount },
        ..
    } = &mut life.action
    else {
        panic!("life delta")
    };
    *amount = Expr::Compute(Box::new(IntOperation::FromNat {
        value: Expr::Frozen(Box::new(NatFrozen::ReceiptActual {
            receipt: MeasuredReceipt::Cards {
                receipt: ReceiptReference::new(receipt),
            },
        })),
    }));
    WellFormedCardProgram::check(raw).unwrap()
}

#[test]
fn a_foreign_event_is_rejected_inside_the_paid_continuation() {
    let mut raw = paid_subject().card().clone();
    let Node::Control {
        control: Control::Pay { on_paid, .. },
    } = &mut raw.abilities[0].node.body.as_mut().unwrap().steps[0].node
    else {
        panic!("payment")
    };
    let Node::Instruction { instruction } = &mut on_paid.steps[0].node else {
        panic!("movement")
    };
    let Action::Move {
        objects: Selector::Objects { objects },
        ..
    } = &mut instruction.action
    else {
        panic!("event subject")
    };
    objects[0] = ObjectOperand::FromExpression {
        value: Box::new(Expr::Frozen(Box::new(ObjectFrozen::EnterFieldObject {
            event: Binding::new(999, ScopeId(999)),
        }))),
    };
    assert_eq!(
        WellFormedCardProgram::check(raw).unwrap_err().reason,
        WellFormedReason::UnsupportedShape
    );
}

#[test]
fn paid_grants_cannot_transfer_the_outer_subject_to_an_independent_ability() {
    for reference in ["this", "it"] {
        let tree = equipment_played::tree(
            &json!({"auto":{
                "on":{"enter_field":{"who":"opp","sel":{"kind":"follower"}}},
                "do":[{"pay":{"cost":{"act_self":true},"do":[
                    {"grant":{"on":"this","until":"turn","abilities":[{"auto":{
                        "on":{"phase":{"whose":"self","which":"end"}},
                        "do":[{"move":{"ref":reference,"to":"cemetery"}}]
                    }}]}}
                ]}}]
            }}),
            "unit-amulet",
        );
        let result = lowerer().lower(&tree);
        if reference == "this" {
            result.unwrap();
        } else {
            assert_eq!(result.unwrap_err().code, "unsupported_construct");
        }
    }
}
