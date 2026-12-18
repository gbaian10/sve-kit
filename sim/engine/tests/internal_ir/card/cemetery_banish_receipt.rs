use super::*;
use alloc::collections::BTreeMap;
use sve_engine::ir::lowering::LoweringError;

fn tree(query: &Value, interrupt: bool) -> Value {
    let mut actions = vec![json!({"choose":{"bind":"fuel","from":query,"n":4_u8}})];
    if interrupt {
        actions.extend([
            json!({"choose":{"bind":"one","from":{"who":"self","zone":"cemetery","kind":"amulet"},"n":1_u8}}),
            json!({"move":{"ref":"one","to":"hand"}}),
        ]);
    }
    actions.extend([
        json!({"banish":{"ref":"fuel","result":"banished"}}),
        json!({"if":{"cond":{"cmp":{"left":{"count_of":"banished"},"op":"eq","right":4_u8}},"then":[{"move":{"ref":"this","to":"hand"}}]}}),
    ]);
    equipment_played::tree(
        &json!({"spell":{"do":[{"optional":{"do":actions}}]}}),
        "unit-spell",
    )
}

fn lower(tree: &Value) -> Result<BTreeMap<String, WellFormedCardProgram>, LoweringError> {
    lowerer().lower_with_printed_costs(tree, &BTreeMap::from([("unit-spell".to_owned(), Nat(1))]))
}

#[test]
fn only_an_exact_own_cemetery_choice_can_name_this_banish_receipt() {
    for query in [
        json!({"who":"opp","zone":"cemetery"}),
        json!({"who":"self","zone":"ex"}),
        json!({"who":"self","zone":"field"}),
        json!({"who":"self","zone":["cemetery","banish"]}),
    ] {
        lower(&tree(&query, false)).unwrap_err();
    }
    let mut variable = tree(&json!({"who":"self","zone":"cemetery"}), false);
    let choice = variable["cards"]["unit-spell"]["abilities"][0]["spell"]["do"][0]["optional"]["do"][0]["choose"].as_object_mut().unwrap();
    choice.remove("n");
    choice.insert("upto".into(), json!(4_u8));
    lower(&variable).unwrap_err();

    let mut source = tree(&json!({"who":"self","zone":"cemetery"}), false);
    let body = &mut source["cards"]["unit-spell"]["abilities"][0]["spell"]["do"];
    body[0]["optional"]["do"][2] = json!({"move":{"ref":"banished","to":"hand"}});
    lower(&source).unwrap_err();

    let mut escape = tree(&json!({"who":"self","zone":"cemetery"}), false);
    let body = &mut escape["cards"]["unit-spell"]["abilities"][0]["spell"]["do"];
    let read = body[0]["optional"]["do"]
        .as_array_mut()
        .unwrap()
        .pop()
        .unwrap();
    body.as_array_mut().unwrap().push(read);
    lower(&escape).unwrap_err();
}
