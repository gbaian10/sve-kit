use super::*;

fn end_step(zone: &str, steps: &Value) -> Value {
    json!({"zone":zone,"on":{"phase":{"whose":"self","which":"end"}},"do":steps})
}

fn source_program(condition: &Value, driver: Value) -> Value {
    let steps = json!([{"if":{"cond":condition,"then":[{"life":{"who":"self","delta":1}}]}}]);
    let mut tree = evolution_linked_movement::tree(&[
        ("auto", end_step("field", &steps)),
        ("auto", end_step("ex", &steps)),
        (
            "lastword",
            json!({"do":[{"move":{"ref":"this","to":"ex"}}]}),
        ),
    ]);
    let mut mover = evolution_linked_movement::tree(&[("auto", driver)]);
    mover["cards"]["unit-follower"]["abilities"][0]["line"] = json!(4_u8);
    tree["cards"]["unit-amulet"] = mover["cards"]["unit-follower"].take();
    tree
}

#[test]
fn physical_source_zone_rejects_private_zones_and_other_operands() {
    for condition in [
        json!({"physical_source_in_zone":"hand"}),
        json!({"physical_source_in_zone":{"ref":"target","zone":"field"}}),
    ] {
        let driver = end_step("field", &json!([{"life":{"who":"self","delta":0}}]));
        lowerer()
            .lower(&source_program(&condition, driver))
            .unwrap_err();
    }
}
