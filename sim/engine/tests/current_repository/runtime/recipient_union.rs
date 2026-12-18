use super::*;
use sve_engine::game::internal::InstructionOutcome;

fn position(seat: &str, source: &str, material: &str, count: usize, life: u8) -> Value {
    let opponent = if seat == "P1" { "P2" } else { "P1" };
    let mut initial = draw_position();
    initial["turn"]["active"] = json!(seat);
    initial["players"][seat]["zones"]["hand"] = json!([{"id":"source","card":source}]);
    initial["players"][seat]["zones"]["field"] = json!([{"id":"ally","card":"BP04-117"}]);
    initial["players"][seat]["zones"]["cemetery"] = json!(
        (0..count)
            .map(|i| json!({"id":format!("grave-{i}"),"card":material}))
            .chain([json!({"id":"wrong","card":"BP01-037"})])
            .collect::<Vec<_>>()
    );
    initial["players"][seat]["zones"]["ex"] = json!([{"id":"outside","card":material}]);
    initial["players"][opponent]["leader"]["life"] = json!(life);
    initial["players"][opponent]["zones"]["hand"] = json!([]);
    initial["players"][opponent]["zones"]["field"] = json!([
        {"id":"first","card":"BP04-117"},{"id":"second","card":"BP04-117"},
        {"id":"amulet","card":"BP09-102"}
    ]);
    initial["players"][opponent]["zones"]["cemetery"] = json!([{"id":"foreign","card":material}]);
    initial
}

fn assert_batch(game: &mut Game, result: &Activation, seat: &str, life: u8, amount: u8) {
    let opponent = if seat == "P1" { "P2" } else { "P1" };
    let quantities = result
        .progress
        .receipts
        .values()
        .filter_map(|receipt| {
            if let InstructionOutcome::Damage(quantity) = receipt {
                Some(quantity)
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(
        quantities.as_slice(),
        [&DamageQuantityOutcome {
            requested: Int(i64::from(amount).checked_mul(3).unwrap()),
            actual: Nat(u64::from(amount).checked_mul(3).unwrap())
        }],
        "leader and followers produce one joint damage receipt"
    );
    let hits = result
        .progress
        .facts
        .iter()
        .filter_map(|fact| {
            if let Fact::Damage(event) = fact {
                Some(event)
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(
        hits.len(),
        3,
        "only one enemy leader and two enemy followers take damage"
    );
    assert!(
        hits.iter()
            .all(|event| event.amount.0.get() == u64::from(amount)),
        "every recipient receives the same evaluated amount"
    );
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(
        state[opponent]["leader"]["life"],
        i64::from(life).checked_sub(i64::from(amount)).unwrap(),
        "The opposing leader takes the same batch amount"
    );
    for id in ["first", "second"] {
        assert_eq!(
            state["objects"][id]["damage"], amount,
            "Both enemy followers receive the batch damage"
        );
    }
    assert_eq!(
        state["objects"]["ally"]["damage"], 0_u8,
        "Friendly followers are outside the recipients"
    );
    if life == 1 {
        assert_ne!(
            state["game"]["ended"], true,
            "the full damage batch precedes the pending check timing"
        );
        game.resume_internal_card().unwrap();
        let after_check = game.projection(View::Referee).unwrap();
        assert_eq!(
            after_check["game"]["ended"], true,
            "leader defeat is checked after the joint damage application"
        );
        assert_eq!(
            after_check["game"]["winner"], seat,
            "Lethal damage awards the batch controller the win"
        );
    }
}

#[test]
fn bp18_088_same_damage_batch_hits_followers_even_when_leader_damage_is_lethal() {
    for printing in ["BP18-088", "BP18-P37"] {
        for seat in ["P1", "P2"] {
            for count in [9_usize, 10] {
                for life in [1_u8, 20] {
                    let mut game = game(&position(seat, printing, "BP18-088", count, life));
                    let result = resolved(
                        game.play_internal_card(
                            "source",
                            PlayerId {
                                seat: seat_number(seat),
                            },
                        )
                        .unwrap(),
                    );
                    assert_batch(
                        &mut game,
                        &result,
                        seat,
                        life,
                        if count == 10 { 2 } else { 1 },
                    );
                }
            }
        }
    }
}
