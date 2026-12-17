use super::*;

fn observer(who: &str) -> WellFormedCardProgram {
    lowerer()
        .lower(&equipment_played::tree(
            &json!({"auto":{
                "on":{"enter_field":{"who":who,"sel":{"kind":"follower"}}},
                "do":[{"damage":{"to":"it","n":1}}]
            }}),
            "unit-amulet",
        ))
        .unwrap()
        .remove("unit-amulet")
        .unwrap()
}

fn initial() -> Value {
    let mut state = setup(1, json!([{"id":"draw","card":"unit-follower"}]));
    state["players"]["P1"]["zones"]["field"] = json!([{"id":"observer","card":"unit-amulet"}]);
    state["players"]["P1"]["zones"]["hand"] = json!([{"id":"incoming","card":"unit-follower"}]);
    state
}

#[test]
fn damage_subject_shorthand_needs_an_object_event() {
    for head in [
        json!({"auto":{"on":{"phase":{"whose":"self","which":"end"}},"do":[]}}),
        json!({"activate":{"cost":{"pp":0},"do":[]}}),
    ] {
        let mut tree = equipment_played::tree(&head, "unit-amulet");
        let entry = &mut tree["cards"]["unit-amulet"]["abilities"][0];
        let family = if head.get("auto").is_some() {
            "auto"
        } else {
            "activate"
        };
        entry[family]["do"] = json!([{"damage":{"to":{"leader":"opp"},"n":1}}]);
        lowerer().lower(&tree).unwrap();
        tree["cards"]["unit-amulet"]["abilities"][0][family]["do"][0]["damage"]["to"] = json!("it");
        assert_eq!(
            lowerer().lower(&tree).unwrap_err().code,
            "unsupported_construct"
        );
    }
}

#[test]
fn the_recipient_permission_does_not_authorize_event_objects_as_damage_sources() {
    let valid = observer("self");
    let mut raw = valid.card().clone();
    let body = raw.abilities[0].node.body.as_mut().unwrap();
    let Node::Instruction { instruction } = &mut body.steps[0].node else {
        panic!("damage")
    };
    let Action::Damage {
        recipients:
            RecipientSet::Objects {
                objects: Selector::Objects { objects },
            },
        source,
        ..
    } = &mut instruction.action
    else {
        panic!("event recipient")
    };
    *source = ObjectView::Current {
        object: Box::new(objects[0].clone()),
    };
    let invalid = WellFormedCardProgram::check(raw).unwrap();
    let mut game = Game::new(
        catalog(),
        &initial(),
        &Value::Null,
        &Value::Null,
        "source-boundary",
    )
    .unwrap();
    let error = game
        .load_internal_card("unit-amulet", &invalid)
        .unwrap_err();
    assert!(
        matches!(&error, sve_engine::EngineFailure::Unsupported(message)
            if message.contains("requirements") && message.contains("/action/source/object")),
        "the event recipient does not authorize the damage source: {error:?}"
    );
}
