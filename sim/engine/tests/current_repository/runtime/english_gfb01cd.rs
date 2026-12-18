use super::admission_bp_cp_fixture::{actor, evolve, game, position, settle};
use super::english_cards::{settle_all, state, take_all};
use super::*;

fn goblins(prefix: &str, count: usize) -> Value {
    json!(
        (0..count)
            .map(|index| json!({"id":format!("{prefix}-{index}"),"card":"BP01-171"}))
            .collect::<Vec<_>>()
    )
}

fn end_phase(board: &mut Game) {
    board
        .internal_rule_action(&json!({"do":"end-phase"}))
        .unwrap();
    settle(board);
}

#[test]
fn evolved_elysian_saint_hares_rewards_the_higher_roller() {
    for (dice, mine, theirs) in [([5_u8, 2_u8], 23_u8, 20_u8), ([3, 3], 23, 23)] {
        let mut initial = position("GFB01d-006EN");
        initial["players"]["P1"]["zones"]["hand"] = json!([]);
        initial["players"]["P1"]["zones"]["field"] = json!([{"id":"source","card":"GFB01d-006EN"}]);
        initial["players"]["P1"]["zones"]["evolve_deck"] =
            json!([{"id":"form","card":"GFB01d-007EN"}]);
        initial["players"]["P1"]["zones"]["deck"] = goblins("mine", 3);
        initial["players"]["P2"]["zones"]["deck"] = goblins("theirs", 3);
        let mut board = Game::from_selected_effects(
            selection().clone(),
            &initial,
            &Value::Null,
            &json!({"dice":dice}),
            "elysian",
        )
        .unwrap();
        evolve(&mut board, "form", 1);
        let after = state(&board);
        assert_eq!(after["P1"]["leader"]["life"], mine, "{dice:?}");
        assert_eq!(after["P2"]["leader"]["life"], theirs, "{dice:?}");
        // Saint-Hares draws first; each highest roller draws again.
        let hand = |seat: &str| after[seat]["hand"].as_array().unwrap().len();
        assert_eq!(hand("P1"), 2, "{dice:?}");
        assert_eq!(hand("P2"), usize::from(theirs == 23), "{dice:?}");
    }
}

#[test]
fn valhallan_general_resets_its_defense_to_four_at_end() {
    let mut initial = position("GFB01d-019EN");
    initial["players"]["P1"]["zones"]["hand"] = json!([]);
    initial["players"]["P1"]["zones"]["field"] = json!([{
        "id":"source","card":"GFB01d-019EN","state":{"hp":8_u8,"max_hp":8_u8}
    }]);
    let mut board = game(&initial);
    end_phase(&mut board);
    assert_eq!(state(&board)["objects"]["source"]["hp"], 4_u8);
}

#[test]
fn demonic_storm_uses_a_cemetery_demons_attack_and_summons_it_at_twenty() {
    for (fillers, summoned) in [(19_usize, true), (4, false)] {
        let mut initial = position("GFB01c-021EN");
        let mut grave = vec![json!({"id":"demon","card":"BP01-101"})];
        grave.extend(
            goblins("grave", fillers)
                .as_array()
                .unwrap()
                .iter()
                .cloned(),
        );
        initial["players"]["P1"]["zones"]["cemetery"] = json!(grave);
        initial["players"]["P2"]["zones"]["field"] = json!([
            {"id":"tough","card":"BP01-037","state":{"hp":30_u8,"max_hp":30_u8}},
            {"id":"goblin","card":"BP01-171"}
        ]);
        let mut board = game(&initial);
        let step = board.play_internal_card("source", actor()).unwrap();
        take_all(&mut board, step);
        settle_all(&mut board);
        let after = state(&board);
        assert_eq!(after["objects"]["tough"]["damage"], 3_u8, "{after}");
        assert_eq!(after["P2"]["cemetery"], json!(["goblin"]));
        assert_eq!(
            after["P1"]["field"]
                .as_array()
                .unwrap()
                .contains(&json!("demon")),
            summoned,
            "{} in cemetery",
            fillers + 1
        );
    }
}
