use super::*;

#[test]
fn departed_source_reads_its_last_field_posture() {
    // CR 10.11.1: an effect reads the last field state of a card that has already left.
    for (acted, life) in [(false, 21), (true, 22)] {
        let tree = evolution_linked_movement::tree(&[(
            "activate",
            json!({"cost":{"pp":0},"do":[{"move":{"ref":"this","to":"cemetery"}},{"if":{"cond":{"standing":"this"},"then":[{"life":{"who":"self","delta":1}}],"else":[{"life":{"who":"self","delta":2}}]}}]}),
        )]);
        let program = lowerer()
            .lower(&tree)
            .unwrap()
            .remove("unit-follower")
            .unwrap();
        let mut initial = setup(1, json!([]));
        initial["players"]["P1"]["zones"]["hand"] = json!([]);
        initial["players"]["P1"]["zones"]["field"] =
            json!([{"id":"source","card":"unit-follower","state":{"acted":acted}}]);
        let mut game = Game::new(
            catalog(),
            &initial,
            &Value::Null,
            &Value::Null,
            "departed-source-posture",
        )
        .unwrap();
        game.load_internal_card("unit-follower", &program).unwrap();
        resolved(
            game.activate_internal_card(
                "source",
                program.card().abilities[0].node.id,
                PlayerId { seat: 1 },
            )
            .unwrap(),
        );
        assert_eq!(
            game.projection(View::Referee).unwrap()["P1"]["leader"]["life"],
            life
        );
    }
}
