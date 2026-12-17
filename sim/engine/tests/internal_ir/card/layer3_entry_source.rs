use super::*;

fn tree(before: &[Value], after: &[Value]) -> Value {
    let mut tree = evolution_linked_movement::tree(&[(
        "fanfare",
        json!({"do":[{"choice":{
            "n":1,"instead":[{"if":{"entered_by":{"ref":"this","by":"ability","source":{"trait":"ウマ娘"}}},"upto":2}],
            "options":[[{"life":{"who":"self","delta":1}}],[{"life":{"who":"self","delta":2}}]]
        }}]}),
    )]);
    let mut actions = before.to_vec();
    actions.push(json!({"move":{"ref":"incoming","to":"field","result":"entered"}}));
    actions.extend_from_slice(after);
    let producer = evolution_linked_movement::tree(&[(
        "activate",
        json!({
            "cost":{"pp":0},"targets":[{"bind":"incoming","from":{"who":"self","zone":"cemetery","kind":"follower"},"n":1}],
            "do":actions
        }),
    )]);
    tree["cards"]["unit-source"] = producer["cards"]["unit-follower"].clone();
    tree
}

#[test]
fn entry_source_condition_keeps_method_scope_and_trait_filters_closed() {
    let mut by_play = tree(&[], &[]);
    by_play["cards"]["unit-follower"]["abilities"][0]["fanfare"]["do"][0]["choice"]["instead"][0]
        ["if"]["entered_by"]["by"] = json!("play");
    lowerer().lower(&by_play).unwrap_err();
    let mut filtered = tree(&[], &[]);
    filtered["cards"]["unit-follower"]["abilities"][0]["fanfare"]["do"][0]["choice"]["instead"]
        [0]["if"]["entered_by"]["source"]["kind"] = json!("follower");
    lowerer().lower(&filtered).unwrap_err();
    let mut outside = tree(&[], &[]);
    let ability = &mut outside["cards"]["unit-follower"]["abilities"][0];
    let body = ability.as_object_mut().unwrap().remove("fanfare").unwrap();
    ability["activate"] = body;
    ability["activate"]["cost"] = json!({"pp":0});
    lowerer().lower(&outside).unwrap_err();
}
