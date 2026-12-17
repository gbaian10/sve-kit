use super::*;

fn make(actor: Viewer, private_owner: Viewer, secret: &str, numbers: (i64, i64)) -> Game {
    let me = if actor == Viewer::P1 { "P1" } else { "P2" };
    let hidden = if private_owner == Viewer::P1 {
        "P1"
    } else {
        "P2"
    };
    let mut initial = setup(actor.player().seat, json!([]));
    initial["turn"]["active"] = json!(me);
    for player in ["P1", "P2"] {
        initial["players"][player]["zones"]["hand"] = json!([
            {"id":format!("private-{player}"),"card":"unit-follower"}
        ]);
    }
    initial["players"][hidden]["zones"]["hand"][0]["card"] = json!(secret);
    let state = json!({"power":numbers.0,"hp":numbers.1,"max_hp":numbers.1});
    initial["players"][me]["zones"]["field"] = json!([
        {"id":"source","card":"unit-follower","state":state}
    ]);
    initial["players"][me]["zones"]["ex"] = json!([
        {"id":"ex-first","card":"unit-follower","state":state},
        {"id":"ex-second","card":"unit-follower","state":state},
        {"id":"ex-amulet","card":"unit-amulet"},
        {"id":"ex-spell","card":"unit-spell"}
    ]);
    let current = ObjectView::Current {
        object: Box::new(ObjectOperand::SourceHolder {}),
    };
    let mut entry = ability(
        1,
        [Stat::Attack, Stat::Life]
            .into_iter()
            .zip([1_u64, 2])
            .map(|(stat, id)| {
                source_information::source_hit(
                    id,
                    source_information::source_read(
                        &current,
                        CharacteristicView::Effective,
                        Some(stat),
                    ),
                )
            })
            .collect(),
    );
    entry.node.active_zones = vec![ZoneKind::Ex];
    position(
        Arc::clone(&fixture().catalog),
        &initial,
        Some(&card(vec![entry])),
    )
}

fn read_numbers(game: &mut Game, actor: Viewer) -> (i64, i64) {
    let result = resolved(
        game.activate_internal_card("ex-first", AbilityId(1), actor.player())
            .unwrap(),
    );
    let values = result
        .progress
        .facts
        .iter()
        .filter_map(|fact| {
            if let Fact::Damage(event) = fact {
                assert_eq!(
                    event.source.object, result.source.holder,
                    "the EX holder owns each Current-based damage instruction"
                );
                Some(i64::try_from(event.amount.0.get()).unwrap())
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(values.len(), 2, "both Current stats produced actual damage");
    game.resume_internal_card().unwrap();
    (values[0], values[1])
}

#[test]
fn opposing_hand_secrets_do_not_change_the_full_ex_board_for_either_seat() {
    for actor in [Viewer::P1, Viewer::P2] {
        for viewer in [Viewer::P1, Viewer::P2] {
            let secret_owner = if viewer == Viewer::P1 {
                Viewer::P2
            } else {
                Viewer::P1
            };
            let mut first = make(actor, secret_owner, "unit-spell", (7, 8));
            let mut second = make(actor, secret_owner, "unit-amulet", (7, 8));
            for game in [&mut first, &mut second] {
                assert_eq!(read_numbers(game, actor), (7, 8));
            }
            let before = exact_authority(&first);
            assert_eq!(
                first.observe(viewer).unwrap(),
                second.observe(viewer).unwrap()
            );
            assert_eq!(
                first
                    .battle_observation(viewer, &fixture().references)
                    .unwrap(),
                second
                    .battle_observation(viewer, &fixture().references)
                    .unwrap()
            );
            assert!(
                exact_authority(&first) == before,
                "a hidden hand cannot affect the public numeric projection"
            );
        }
    }
}
