use super::*;

fn input() -> Value {
    evolution_linked_movement::tree(&[(
        "static",
        json!({
            "while":{"not":{"standing":"this"}},
            "effects":[{"must_attack":{"on":{"who":"opp","zone":"field","kind":"follower"}}}]
        }),
    )])
}

#[test]
fn an_attack_requirement_prevents_ending_main_only_while_a_legal_unfulfilled_attack_exists() {
    let program = lowerer()
        .lower(&input())
        .unwrap()
        .remove("unit-follower")
        .unwrap();
    let mut initial = setup(1, json!([]));
    initial["turn"]["active"] = json!("P2");
    initial["players"]["P1"]["zones"]["hand"] = json!([]);
    initial["players"]["P1"]["zones"]["field"] =
        json!([{"id":"s","card":"unit-follower","state":{"acted":true}}]);
    initial["players"]["P2"]["zones"]["field"] = json!([{"id":"attacker","card":"unit-follower"}]);
    let mut board = evolution_linked_movement::loaded(&initial, &program);
    let before = board.projection(View::Referee).unwrap();
    let outcome = board
        .internal_rule_action(&json!({"do":"end-phase"}))
        .unwrap();
    assert_eq!(outcome.outcome, "cannot-play");
    assert_eq!(board.projection(View::Referee).unwrap(), before);
}

#[test]
fn a_requirement_uses_current_posture_abilities_attack_count_and_formal_prohibitions() {
    for case in [
        "required",
        "standing",
        "silenced",
        "acted",
        "attacked",
        "prohibited",
        "newcomer",
    ] {
        let mut value = input();
        if case == "prohibited" {
            let extra = evolution_linked_movement::tree(&[(
                "static",
                json!({"effects":[{"cannot":{"what":"attack","on":"this"}}]}),
            )]);
            let mut ability = extra["cards"]["unit-follower"]["abilities"][0].clone();
            ability["line"] = json!(2);
            value["cards"]["unit-follower"]["abilities"]
                .as_array_mut()
                .unwrap()
                .push(ability);
        }
        let program = lowerer()
            .lower(&value)
            .unwrap()
            .remove("unit-follower")
            .unwrap();
        let mut initial = setup(1, json!([]));
        initial["turn"]["active"] = json!("P2");
        initial["players"]["P1"]["zones"]["hand"] = json!([]);
        initial["players"]["P1"]["zones"]["field"] = json!([{
            "id":"s","card":"unit-follower","state":{"acted":case!="standing","silenced":case=="silenced"}
        }]);
        initial["players"]["P2"]["zones"]["field"] = json!([{
            "id":"attacker","card":"unit-follower","state":{
                "acted":case=="acted","attacks_this_turn":u8::from(case=="attacked"),
                "entered_this_turn":case=="newcomer"
            }
        }]);
        let mut board = evolution_linked_movement::loaded(&initial, &program);
        assert_eq!(
            board
                .internal_rule_action(&json!({"do":"end-phase"}))
                .unwrap()
                .outcome,
            if case == "required" {
                "cannot-play"
            } else {
                "resolved"
            },
            "case {case}"
        );
    }
}

#[test]
fn grant_intervals_must_match_their_expiry_player_and_have_one_supported_interval() {
    let value = evolution_linked_movement::tree(&[(
        "activate",
        json!({"cost":{"pp":0},"do":[
            {"grant":{"on":"this","keywords":["bane"],"until":{"during_next_turn":{"who":"opp"}}}}
        ]}),
    )]);
    let programs = lowerer().lower(&value).unwrap();
    for case in ["different-player", "no-expiry", "repeated-interval"] {
        let mut raw = programs["unit-follower"].card().clone();
        let Node::Instruction { instruction } =
            &mut raw.abilities[0].node.body.as_mut().unwrap().steps[0].node
        else {
            panic!("grant instruction");
        };
        let Action::Grant { duration, .. } = &mut instruction.action else {
            panic!("grant action");
        };
        match case {
            "different-player" => {
                duration.end = DurationEnd::NextTurnEnd {
                    player: PlayerRef::Controller {},
                }
            }
            "no-expiry" => duration.end = DurationEnd::NoTemporalExpiry {},
            _ => duration.intervals.push(duration.intervals[0].clone()),
        }
        assert!(WellFormedCardProgram::check(raw).is_err(), "{case}");
    }
}
