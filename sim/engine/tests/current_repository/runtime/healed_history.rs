use super::event_cemetery::finish_checks;
use super::event_combat_life::life;
use super::*;
use sve_engine::game::internal::DecisionView;

fn with_changes(initial: &Value, changes: &[(bool, i64)]) -> Game {
    let mut initial = initial.clone();
    initial["players"]["P1"]["zones"]["field"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"producer","card":"producer"}));
    let mut board = Game::from_selected_effects(
        producer_selection().clone(),
        &initial,
        &Value::Null,
        &Value::Null,
        "real-healed-history",
    )
    .unwrap();
    let actions = changes
        .iter()
        .map(|&(own, delta)| {
            life(
                if own {
                    PlayerRef::Controller {}
                } else {
                    PlayerRef::RequireOne {
                        players: Box::new(PlayerSet {
                            relation: PlayerRelation::Opponents,
                            relative_to: PlayerRef::Controller {},
                            cardinality: Cardinality {
                                minimum: Nat(1),
                                maximum: Some(Nat(1)),
                            },
                            text_quantifier: TextQuantifier::One,
                        }),
                    }
                },
                delta,
            )
        })
        .collect();
    board
        .load_internal_card("producer", &producer_steps(actions))
        .unwrap();
    resolved(
        board
            .activate_internal_card("producer", AbilityId(1), PlayerId { seat: 1 })
            .unwrap(),
    );
    finish_checks(&mut board);
    board
}
fn awaiting(play: CardPlay) -> DecisionView {
    let CardPlay::Awaiting(question) = play else {
        panic!("the real printed target or material choice");
    };
    question
}
fn ability(number: &str, ordinal: usize) -> AbilityId {
    producer_selection().current[number]
        .program
        .card()
        .abilities
        .iter()
        .filter(|entry| entry.node.kind == AbilityKind::Activated)
        .nth(ordinal)
        .unwrap()
        .node
        .id
}

#[test]
fn both_orchid_prints_require_own_healing_before_paying_act_and_buff_only_the_chosen_academy_follower()
 {
    for number in ["BP21-099", "BP21-P52"] {
        for healed in [false, true] {
            let mut initial = draw_position();
            initial["players"]["P1"]["zones"]["field"] = json!([
                {"id":"source","card":number},{"id":"ally","card":"BP21-055"},
                {"id":"ordinary","card":"BP01-171"}
            ]);
            let mut board = with_changes(&initial, &[(true, i64::from(healed))]);
            let before = board.projection(View::Referee).unwrap();
            let play =
                board.activate_internal_card("source", ability(number, 0), PlayerId { seat: 1 });
            if !healed {
                assert!(
                    matches!(play, Err(EngineFailure::IllegalPlay(_))),
                    "the printed usability condition refuses before targets or payment"
                );
                assert_eq!(
                    board.projection(View::Referee).unwrap(),
                    before,
                    "refusal pays no act or resource"
                );
                continue;
            }
            let q = awaiting(play.unwrap());
            let InputDomain::Targets(domain) = q.domain else {
                panic!("the academy follower target");
            };
            assert_eq!(
                domain.members.len(),
                1,
                "the ordinary follower and amulet are ineligible"
            );
            assert_eq!(domain.members[0].card.as_deref(), Some("BP21-055"));
            resolved(
                board
                    .answer_internal_card(
                        q.actor,
                        q.token,
                        Answer::Targets(vec![domain.members[0].handle]),
                    )
                    .unwrap(),
            );
            finish_checks(&mut board);
            let state = board.projection(View::Referee).unwrap();
            assert_eq!(state["objects"]["source"]["acted"], true);
            for stat in ["power", "hp"] {
                assert_eq!(
                    state["objects"]["ally"][stat].as_i64().unwrap(),
                    before["objects"]["ally"][stat].as_i64().unwrap() + 1
                );
                assert_eq!(
                    state["objects"]["ordinary"][stat],
                    before["objects"]["ordinary"][stat]
                );
            }
            assert_eq!(
                state["P1"]["pp"]["current"], 10_u8,
                "the first ability pays act only"
            );
        }
    }
}
