use crate::game::Game;
use crate::game::player::Answer;
use crate::game::player::Viewer;
use crate::game::replay::Coordinates;
use crate::game::turn_state::{EndStage, Flow};
use crate::policy::{Choice, Meter, Speculation, Standing};
use alloc::sync::Arc;
use serde_json::{Value, json};

/// The end of a turn whose schedule cannot begin another: advancing closes the turn and hands
/// it to the other seat before it fails.
fn exhausted_end() -> Game {
    let position = json!({
        "history":"explicit",
        "turn":{"active":"P1","first_player":"P1","phase":"end","elapsed_turns":{"P1":1_u8,"P2":0_u8}},
        "players":{"P1":{"leader":{"life":20_u8}},"P2":{"leader":{"life":20_u8}}},
        "semantic_state":{"turn_schedule":{"current":u64::MAX}}
    });
    let mut game = Game::new(
        Arc::default(),
        &position,
        &Value::Null,
        &Value::Null,
        "exhausted-end",
    )
    .unwrap();
    game.state.flow = Flow::End {
        stage: EndStage::Discard,
    };
    game
}

#[test]
fn an_authority_fault_while_advancing_restores_the_position() {
    let mut game = exhausted_end();
    let before = serde_json::to_value(&game).unwrap();
    game.advance_player_input();
    assert!(game.player_fault.is_some());
    assert_eq!(
        serde_json::to_value(&game).unwrap(),
        before,
        "the authority keeps its rollback"
    );
}

#[test]
fn a_supposed_fault_while_advancing_keeps_no_rollback_and_shows_only_the_fault() {
    let mut game = exhausted_end();
    game.replay = Coordinates::for_deal(&game);
    let before = serde_json::to_value(&game).unwrap();
    let mut supposed = game.clone();
    supposed.advance_player_input();
    assert!(supposed.player_fault.is_some());
    assert_ne!(
        serde_json::to_value(&supposed).unwrap(),
        before,
        "a supposed deal is left where it failed"
    );
    assert_eq!(supposed.deferred_question(), None);
    let branch = Speculation::new(supposed, Viewer::P1);
    assert_eq!(branch.standing(), Standing::Fault);
    assert_eq!(branch.observation(), None);
    let empty: [Choice; 0] = [];
    assert_eq!(branch.candidates(4).unwrap().choices, empty);
    let mut meter = Meter::new(3);
    let pass = Choice::Decision(Answer::Quick(None));
    assert!(branch.step(&pass, &mut meter).is_none());
    let mut stalled = branch.branch(&mut meter);
    assert_eq!(stalled.advance(&pass, &mut meter), None);
    assert_eq!(stalled.settle(&mut meter), (false, false));
    assert_eq!((meter.edges, meter.faults, meter.left()), (0, 0, 3));
    assert_eq!(
        serde_json::to_value(&game).unwrap(),
        before,
        "the origin is untouched"
    );
}
