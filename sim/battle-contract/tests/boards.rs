//! A delta rebuilds exactly the board it was taken from, and a client refuses one that does
//! not follow the board it holds.

#![expect(
    clippy::unwrap_used,
    reason = "A missing or malformed fixture must fail the test."
)]

use serde_json::{Value, json};
use sve_battle_contract::observation::BattleObservation;
use sve_battle_contract::{
    BattleUpdate, BoardChanges, BoardDelivery, BoardMismatch, Nat, SeatBoard, Section, decode,
};

fn full() -> BattleObservation {
    decode(include_str!("../fixtures/observation/full.json")).unwrap()
}

/// `full` with one object changed, one gone, one added, and several sections changed.
fn changed() -> BattleObservation {
    let mut value = serde_json::to_value(full()).unwrap();
    let objects = value
        .pointer_mut("/objects")
        .unwrap()
        .as_object_mut()
        .unwrap();
    let mut handles = objects.keys().cloned();
    let (first, second) = (handles.next().unwrap(), handles.next().unwrap());
    let moved = objects.remove(&second).unwrap();
    objects.insert("o-new".into(), moved);
    let facing = objects.get_mut(&first).unwrap().get_mut("facing").unwrap();
    *facing = json!(if facing == "up" { "down" } else { "up" });
    let mut set = |pointer: &str, new: Value| *value.pointer_mut(pointer).unwrap() = new;
    set("/players/1/life", json!(3_u8));
    set("/turn/elapsed_turns", json!([7_u8, 6_u8]));
    set("/processing", json!([]));
    set("/remembered", json!([]));
    decode(&value.to_string()).unwrap()
}

fn update(seq: u64, board: BoardDelivery) -> BattleUpdate {
    let mut value: Value =
        serde_json::from_str(include_str!("../fixtures/host/update-waiting.json")).unwrap();
    let fields = value.as_object_mut().unwrap();
    // The message's tag belongs to `HostMessage`, not to the update.
    fields.remove("kind");
    fields.insert("update_seq".into(), json!(seq));
    fields.insert("board".into(), serde_json::to_value(board).unwrap());
    decode(&value.to_string()).unwrap()
}

fn baseline(board: BattleObservation) -> BoardDelivery {
    BoardDelivery::Baseline {
        observation: Box::new(board),
    }
}

fn delta(since: u64, changes: BoardChanges) -> BoardDelivery {
    BoardDelivery::Delta {
        since: Nat::try_from(since).unwrap(),
        changes,
    }
}

#[test]
fn changes_rebuild_the_later_board_and_nothing_else() {
    let (before, after) = (full(), changed());
    let changes = BoardChanges::between(&before, &after);
    assert_eq!(changes.upsert.len(), 2, "the changed and the added object");
    assert_eq!(changes.remove.len(), 1);
    let sections: Vec<&str> = changes
        .replace
        .iter()
        .map(|section| match section {
            Section::Turn { .. } => "turn",
            Section::Player { value } if value.seat == sve_battle_contract::Seat::P2 => "p2",
            Section::Processing { .. } => "processing",
            Section::Remembered { .. } => "remembered",
            Section::Attack { .. }
            | Section::Player { .. }
            | Section::Relationships { .. }
            | Section::Costs { .. }
            | Section::Pending { .. }
            | Section::History { .. } => panic!("an unchanged section: {section:?}"),
        })
        .collect();
    assert_eq!(sections, ["turn", "p2", "processing", "remembered"]);
    let mut rebuilt = before.clone();
    changes.apply(&mut rebuilt).unwrap();
    assert_eq!(rebuilt, after);
    assert!(BoardChanges::between(&after, &after).is_empty());
    let mut back = after.clone();
    BoardChanges::between(&after, &before)
        .apply(&mut back)
        .unwrap();
    assert_eq!(back, before);
}

#[test]
fn a_seat_board_follows_its_updates_in_order() {
    let (before, after) = (full(), changed());
    let changes = BoardChanges::between(&before, &after);
    let mut board = SeatBoard::new();
    assert_eq!(
        board.absorb(&update(4, delta(3, changes.clone()))),
        Err(BoardMismatch),
        "a delta before any baseline"
    );
    assert_eq!(
        board.absorb(&update(4, baseline(before.clone()))),
        Ok(&before)
    );
    // An update that delivered nothing new keeps its number; the next delta still names it.
    assert_eq!(
        board.absorb(&update(4, baseline(before.clone()))),
        Ok(&before)
    );
    let resolved = board.resolve(&update(5, delta(4, changes))).unwrap();
    assert_eq!(resolved.observation(), Some(&after));
    assert_eq!(
        board.absorb(&update(7, delta(5, BoardChanges::default()))),
        Ok(&after)
    );
    assert_eq!(
        board.absorb(&update(8, delta(6, BoardChanges::default()))),
        Err(BoardMismatch),
        "a delta that skips an update"
    );
    assert_eq!(
        board.absorb(&update(8, delta(7, BoardChanges::default()))),
        Err(BoardMismatch),
        "a refused delta drops the board, so even the last good update is no base"
    );
    board.absorb(&update(8, baseline(after.clone()))).unwrap();
    assert_eq!(
        board.absorb(&update(9, delta(8, BoardChanges::between(&before, &after)))),
        Err(BoardMismatch),
        "removing a handle the board does not hold"
    );
}
