use super::*;
use crate::{board_fixture, board_fixtures};
use sve_engine::battle::{BattleReferences, ProjectionError};
use sve_engine::game::player::{
    Command, Input, OpeningAnswer, OpeningQuestion, QuestionShape, SubmissionKind, Viewer,
};

fn position(seat: u32) -> Value {
    let mut value = board_fixtures::setup(seat, json!([]));
    value["players"]["P1"]["ep_capacity"] = json!(0_i32);
    value["players"]["P1"]["sep_available_from"] = Value::Null;
    value["players"]["P2"]["ep"] = json!(1_i32);
    value["players"]["P2"]["ep_capacity"] = json!(3_i32);
    value["players"]["P2"]["sep"] = json!(1_i32);
    value["players"]["P2"]["sep_available_from"] = json!(6_u32);
    value
}

fn try_game(initial: &Value) -> sve_engine::Result<Game> {
    Game::new(
        Arc::clone(&board_fixture::fixture()?.catalog),
        initial,
        &Value::Null,
        &Value::Null,
        "wire-resources",
    )
}

fn game(initial: &Value) -> Game {
    let mut game = try_game(initial).unwrap();
    for number in ["unit-follower", "unit-spell", "unit-amulet"] {
        game.load_internal_card(number, &card(vec![])).unwrap();
    }
    game
}

fn players(game: &Game, viewer: Viewer) -> Value {
    let before = exact_authority(game);
    let board = game
        .battle_observation(viewer, &board_fixture::fixture().unwrap().references)
        .unwrap();
    assert!(
        exact_authority(game) == before,
        "resource projection cannot mutate the authority"
    );
    serde_json::to_value(board.players).unwrap()
}

#[test]
fn evolution_resource_initial_states_reject_inconsistent_ep_capacity() {
    for seat in ["P1", "P2"] {
        for (ep, capacity) in [
            (-1_i64, Some(3_i64)),
            (1, Some(0)),
            (0, Some(-1)),
            (-1, None),
        ] {
            let mut initial = position(1);
            let player = initial["players"][seat].as_object_mut().unwrap();
            player.insert("ep".into(), json!(ep));
            if let Some(capacity) = capacity {
                player.insert("ep_capacity".into(), json!(capacity));
            } else {
                player.remove("ep_capacity");
            }
            assert!(
                matches!(
                    try_game(&initial),
                    Err(sve_engine::EngineFailure::Invalid(_))
                ),
                "a malformed EP pool must fail loading before any native command runs"
            );
        }
    }
}

#[test]
fn evolution_resource_initial_states_reject_positive_sep_without_unlock() {
    for seat in ["P1", "P2"] {
        let mut initial = position(1);
        initial["players"][seat]["sep"] = json!(1_i32);
        initial["players"][seat]["sep_available_from"] = Value::Null;
        assert!(
            matches!(
                try_game(&initial),
                Err(sve_engine::EngineFailure::Invalid(_))
            ),
            "allocated SEP must have a schedule when the authority is loaded"
        );
    }
}

#[test]
fn evolution_resource_initial_states_reject_negative_sep() {
    for seat in ["P1", "P2"] {
        for amount in [-1_i64, i64::MIN] {
            for unlock in [None, Some(Value::Null), Some(json!(9_u64))] {
                let mut initial = position(1);
                let player = initial["players"][seat].as_object_mut().unwrap();
                player.insert("sep".into(), json!(amount));
                if let Some(unlock) = unlock {
                    player.insert("sep_available_from".into(), unlock);
                } else {
                    player.remove("sep_available_from");
                }
                assert!(
                    matches!(
                        try_game(&initial),
                        Err(sve_engine::EngineFailure::Invalid(_))
                    ),
                    "CR 3.2.6.1 excludes negative SEP before any native command runs"
                );
            }
        }
    }
}

#[test]
fn evolution_resource_initial_states_default_missing_fields_from_the_pool() {
    for first in ["P1", "P2"] {
        for actor in [Viewer::P1, Viewer::P2] {
            let seat = if actor == Viewer::P1 { "P1" } else { "P2" };
            for (sep, unlock) in [
                (0_i64, None),
                (1, Some(if first == seat { 7_u64 } else { 6_u64 })),
            ] {
                let mut initial = position(1);
                initial["turn"]["first_player"] = json!(first);
                let player = initial["players"][seat].as_object_mut().unwrap();
                player.insert("ep".into(), json!(2_i32));
                player.insert("sep".into(), json!(sep));
                player.remove("ep_capacity");
                player.remove("sep_available_from");
                let game = game(&initial);
                assert_ep(&game, actor.player().seat, (2, 2, 0));
                assert_sep(
                    &game,
                    &board_fixture::fixture().unwrap().references,
                    actor,
                    sep,
                    unlock,
                );
            }
        }
    }
}

fn assert_ep(game: &Game, seat: u32, expected: (i64, i64, i64)) {
    let index = usize::from(seat != 1);
    for viewer in [Viewer::P1, Viewer::P2] {
        let state = players(game, viewer);
        assert_eq!(
            (
                state[index]["ep"].as_i64(),
                state[index]["ep_capacity"].as_i64(),
                state[index]["ep_used"].as_i64()
            ),
            (Some(expected.0), Some(expected.1), Some(expected.2)),
            "both viewers receive the same authoritative EP pool"
        );
    }
}

fn increase(game: &mut Game, seat: u32, amount: i64) -> sve_engine::Result<Progress> {
    increases(game, seat, &[amount])
}

fn increases(game: &mut Game, seat: u32, amounts: &[i64]) -> sve_engine::Result<Progress> {
    let steps = amounts
        .iter()
        .enumerate()
        .map(|(index, amount)| {
            instruction(
                u64::try_from(index).unwrap().checked_add(1).unwrap(),
                Action::Resource {
                    player: PlayerRef::Controller {},
                    resource: Resource::Ep,
                    operation: ResourceOperation::Add,
                    amount: Expr::Literal(Int(*amount)),
                },
            )
        })
        .collect();
    game.execute_internal(&checked(steps), &source("synthetic"), context(seat))
}

#[test]
fn wire_evolution_resources_recover_slots_then_expand_for_larger_ep_pools() {
    for seat in [1_u32, 2_u32] {
        let mut initial = position(seat);
        let actor = if seat == 1 { "P1" } else { "P2" };
        initial["players"][actor]["ep"] = json!(1_i32);
        initial["players"][actor]["ep_capacity"] = json!(3_i32);
        let mut game = game(&initial);
        for (amount, expected) in [
            (1_i64, (2_i64, 3_i64, 1_i64)),
            (1, (3, 3, 0)),
            (2, (5, 5, 0)),
        ] {
            increase(&mut game, seat, amount).unwrap();
            assert_ep(&game, seat, expected);
        }
        let before = exact_authority(&game);
        assert!(matches!(
            increase(&mut game, seat, i64::MAX),
            Err(sve_engine::EngineFailure::Invariant(_))
        ));
        assert!(
            exact_authority(&game) == before,
            "an overflowing increase cannot expand the retained capacity"
        );
        assert!(matches!(
            increases(&mut game, seat, &[2_i64, i64::MAX]),
            Err(sve_engine::EngineFailure::Invariant(_))
        ));
        assert!(
            exact_authority(&game) == before,
            "a later failure restores EP capacity grown earlier in the same transaction"
        );
        assert_ep(&game, seat, (5, 5, 0));
    }
}

fn assert_sep(
    game: &Game,
    references: &BattleReferences,
    actor: Viewer,
    stock: i64,
    turn: Option<u64>,
) {
    for viewer in [Viewer::P1, Viewer::P2] {
        let board = game.battle_observation(viewer, references).unwrap();
        let player = board
            .players
            .iter()
            .find(|p| {
                p.seat
                    == if actor == Viewer::P1 {
                        sve_battle_contract::Seat::P1
                    } else {
                        sve_battle_contract::Seat::P2
                    }
            })
            .unwrap();
        assert_eq!(
            player.sep.get(),
            stock,
            "SEP stock comes from the player state"
        );
        assert_eq!(
            player.sep_available_from.map(sve_battle_contract::Nat::get),
            turn,
            "the allocation schedule persists independently of the remaining stock"
        );
    }
}

#[test]
fn wire_evolution_resources_refuse_unsafe_capacity_and_unlock_numbers() {
    for (field, value) in [
        (
            "ep_capacity",
            json!(
                sve_battle_contract::MAX_SAFE_INTEGER
                    .checked_add(1)
                    .unwrap()
            ),
        ),
        (
            "sep_available_from",
            json!(
                sve_battle_contract::MAX_SAFE_INTEGER
                    .checked_add(1)
                    .unwrap()
            ),
        ),
    ] {
        let mut initial = position(1);
        initial["players"]["P2"][field] = value;
        let game = game(&initial);
        assert!(matches!(
            game.battle_observation(Viewer::P1, &board_fixture::fixture().unwrap().references),
            Err(ProjectionError::Range)
        ));
    }
}

fn finish_opening(game: &mut Game, first: Viewer) -> Option<()> {
    for _step in 0_u32..3_u32 {
        let native = [Viewer::P1, Viewer::P2].into_iter().find_map(|viewer| {
            if let Input::Question(question) = game.input(viewer) {
                Some(question)
            } else {
                None
            }
        })?;
        let QuestionShape::Opening(shape) = native.shape else {
            return None;
        };
        let answer = match shape {
            OpeningQuestion::FirstPlayer => OpeningAnswer::FirstPlayer(first),
            OpeningQuestion::Mulligan(_) => OpeningAnswer::Keep,
            OpeningQuestion::StartAmulet(_) => return None,
        };
        assert_eq!(
            game.submit_player(
                native.actor,
                Command::Opening {
                    token: native.token,
                    answer
                }
            )
            .kind,
            SubmissionKind::Applied,
            "each real opening question advances to the next stage"
        );
    }
    Some(())
}

#[test]
fn wire_evolution_resources_follow_real_opening_allocations_for_either_first_player() {
    for first in [Viewer::P1, Viewer::P2] {
        let mut initial = json!({"pregame":true,"players":{}});
        for seat in ["P1", "P2"] {
            initial["players"][seat] = json!({"construction":"class","leader":{"class":"ニュートラル"},"deck_list":(0_u32..8_u32).map(|index|json!({"id":format!("{seat}-deck-{index}"),"card":"unit-spell"})).collect::<Vec<_>>(),"evolve_deck_list":[]});
        }
        let mut game = game(&initial);
        for viewer in [Viewer::P1, Viewer::P2] {
            let before = players(&game, viewer);
            for index in [0_usize, 1_usize] {
                assert_eq!(before[index]["ep_capacity"], 0_i32);
                assert_eq!(before[index]["sep_available_from"], Value::Null);
            }
        }
        finish_opening(&mut game, first).unwrap();
        assert!(
            matches!(game.input(first),Input::Question(question) if matches!(question.shape,QuestionShape::ActionWindow(_)))
        );
        for viewer in [Viewer::P1, Viewer::P2] {
            let after = players(&game, viewer);
            let first_index = usize::from(first != Viewer::P1);
            let other_index = usize::from(first == Viewer::P1);
            assert_eq!(after[first_index]["ep_capacity"], 0_i32);
            assert_eq!(after[other_index]["ep_capacity"], 3_i32);
            assert_eq!(after[first_index]["ep_used"], 0_i32);
            assert_eq!(after[other_index]["ep_used"], 0_i32);
            assert_eq!(after[first_index]["sep_available_from"], 7_u32);
            assert_eq!(after[other_index]["sep_available_from"], 6_u32);
        }
    }
}
