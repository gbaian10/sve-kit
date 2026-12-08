use super::Hypothesis;
use crate::game::Game;
use crate::game::player::{ClosingAnswer, Input, SubmissionKind, Viewer};
use crate::game::turn_state::{EndStage, Flow, TurnPhase};
use crate::policy::{Choice, Meter, Speculation, Standing};
use alloc::sync::Arc;
use serde_json::{Value, json};

fn last_turn() -> Game {
    let position = json!({
        "history":"explicit",
        "turn":{"active":"P1","first_player":"P1","phase":"main","elapsed_turns":{"P1":1_u8,"P2":0_u8}},
        "players":{
            "P1":{"leader":{"life":20_u8},"pp":{"current":0_u8,"max":0_u8}},
            "P2":{"leader":{"life":20_u8},"pp":{"current":0_u8,"max":0_u8}}
        },
        "semantic_state":{"turn_schedule":{"current":u64::MAX}}
    });
    Game::new(
        Arc::default(),
        &position,
        &Value::Null,
        &Value::Null,
        "exhausted-end",
    )
    .unwrap()
}

// Advancing closes the turn and hands it to the other seat before starting it fails.
fn ready_to_end(game: &mut Game) {
    game.state.turn.set_phase(TurnPhase::End);
    game.state.flow = Flow::End {
        stage: EndStage::Discard,
    };
}

#[test]
fn an_authority_fault_while_advancing_restores_the_position() {
    let mut game = last_turn();
    ready_to_end(&mut game);
    let before = serde_json::to_value(&game).unwrap();
    game.advance_player_input();
    assert_eq!(game.input(Viewer::P1), Input::EngineFault);
    assert_eq!(
        serde_json::to_value(&game).unwrap(),
        before,
        "the authority keeps its rollback"
    );
}

#[test]
fn a_supposed_fault_while_advancing_keeps_no_rollback_and_shows_only_the_fault() {
    let game = last_turn();
    let before = serde_json::to_value(&game).unwrap();
    let hypothesis = Hypothesis {
        catalogue: Arc::clone(&game.catalog),
        runtime: game.card_runtime.clone().into_inner(),
        lists: Default::default(),
    };
    let mut supposed = game.hypothetical(Viewer::P1, &hypothesis, 1).unwrap();
    ready_to_end(&mut supposed);
    let before_advancing = serde_json::to_value(&supposed).unwrap();
    let mut probe = supposed.clone();
    probe.advance_player_input();
    assert_eq!(probe.input(Viewer::P1), Input::EngineFault);
    assert!(probe.player_events.suppressed());
    assert_ne!(
        serde_json::to_value(&probe).unwrap(),
        before_advancing,
        "a supposed deal is left where it failed"
    );
    let root = Speculation::new(supposed, Viewer::P1);
    let ready = root.standing();
    assert!(matches!(ready, Standing::Asked { .. }));

    let mut meter = Meter::new(3);
    let discard = Choice::Closing(ClosingAnswer::Discard(vec![]));
    let mut branch = root.branch(&mut meter);
    assert_eq!(
        branch.advance(&discard, &mut meter),
        Some(SubmissionKind::EngineFault)
    );
    assert_eq!(branch.standing(), Standing::Fault);
    assert_eq!(branch.observation(), None);
    let empty: [Choice; 0] = [];
    assert_eq!(branch.candidates(4).unwrap().choices, empty);
    assert!(branch.step(&discard, &mut meter).is_none());
    assert_eq!(branch.advance(&discard, &mut meter), None);
    assert_eq!(branch.settle(&mut meter), (false, false));
    assert_eq!((meter.edges, meter.faults, meter.left()), (0, 1, 2));
    assert_eq!(root.standing(), ready);

    let step = root.step(&discard, &mut meter).unwrap();
    assert_eq!(step.kind, SubmissionKind::EngineFault);
    assert!(!step.settled);
    assert_eq!(step.after.standing(), Standing::Fault);
    assert_eq!((meter.edges, meter.faults, meter.left()), (0, 2, 1));
    assert_eq!(root.standing(), ready);
    assert_eq!(
        serde_json::to_value(&game).unwrap(),
        before,
        "the origin is untouched"
    );
}
