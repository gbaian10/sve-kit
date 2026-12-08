//! A seat's board as an update delivers it: the complete board, or the changes to the board
//! the seat already holds.
//!
//! The host diffs two complete boards it projected for the same seat; a client applies the
//! changes mechanically and holds the same complete board. Nothing here knows any rule.

use crate::common::ObjectHandle;
use crate::message::BattleUpdate;
use crate::number::Nat;
use crate::observation::{
    AttackView, BattleObservation, CostObservation, ObjectView, PendingTrigger, PlayerView,
    ProcessingContext, Relationship, RememberedCard, TurnHistory, TurnView,
};
use alloc::collections::BTreeMap;
use core::error::Error;
use core::fmt;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// How an update delivers its seat's board.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum BoardDelivery {
    /// The complete board; the client replaces whatever board it held.
    Baseline {
        /// Complete board for this seat.
        observation: Box<BattleObservation>,
    },
    /// The changes to the board of this seat's update numbered `since`.
    Delta {
        /// `update_seq` of the seat's update whose board these changes apply to.
        since: Nat,
        /// What changed since that board.
        changes: BoardChanges,
    },
}

/// The changes between two complete boards of one seat.
///
/// Applying them removes the `remove` handles, writes every `upsert` object and replaces each
/// listed section whole; the result equals the later board exactly.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BoardChanges {
    /// Objects that are new or differ, keyed by handle.
    pub upsert: BTreeMap<ObjectHandle, ObjectView>,
    /// Handles no longer on the board, in handle order.
    pub remove: Vec<ObjectHandle>,
    /// Every other section that differs, whole, in board order.
    pub replace: Vec<Section>,
}

/// One board section, replaced whole.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "section", rename_all = "snake_case", deny_unknown_fields)]
pub enum Section {
    /// Public turn state.
    Turn {
        /// New value.
        value: TurnView,
    },
    /// Current attack; `null` when none is declared.
    Attack {
        /// New value.
        value: Option<AttackView>,
    },
    /// One player, found by its `seat`.
    Player {
        /// New value.
        value: Box<PlayerView>,
    },
    /// Typed links between identifiable objects.
    Relationships {
        /// New value.
        value: Vec<Relationship>,
    },
    /// Authorized processing contexts.
    Processing {
        /// New value.
        value: Vec<ProcessingContext>,
    },
    /// Cost quotes.
    Costs {
        /// New value.
        value: CostObservation,
    },
    /// Disclosed pending occurrences.
    Pending {
        /// New value.
        value: Vec<PendingTrigger>,
    },
    /// Committed facts kept for this turn.
    History {
        /// New value.
        value: TurnHistory,
    },
    /// Faces seen earlier.
    Remembered {
        /// New value.
        value: Vec<RememberedCard>,
    },
}

/// The changes do not apply to the board at hand: a client bug or a lost update, never a
/// state to repair by guessing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoardMismatch;

impl fmt::Display for BoardMismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("board changes do not apply to the board held")
    }
}

impl Error for BoardMismatch {}

impl BoardChanges {
    /// The changes that turn `from` into `to`, two boards of the same seat.
    #[must_use]
    pub fn between(from: &BattleObservation, to: &BattleObservation) -> Self {
        // Destructured whole, so a new board field cannot be left out of the changes.
        let BattleObservation {
            viewer: _same_seat,
            objects,
            turn,
            attack,
            players,
            relationships,
            processing,
            costs,
            pending,
            history,
            remembered,
        } = to;
        let upsert = objects
            .iter()
            .filter(|(handle, object)| from.objects.get(*handle) != Some(*object))
            .map(|(handle, object)| (handle.clone(), object.clone()))
            .collect();
        let remove = from
            .objects
            .keys()
            .filter(|handle| !objects.contains_key(*handle))
            .cloned()
            .collect();
        let mut replace = Vec::new();
        if from.turn != *turn {
            replace.push(Section::Turn { value: *turn });
        }
        if from.attack != *attack {
            replace.push(Section::Attack {
                value: attack.clone(),
            });
        }
        for (before, after) in from.players.iter().zip(players) {
            if before != after {
                replace.push(Section::Player {
                    value: Box::new(after.clone()),
                });
            }
        }
        if from.relationships != *relationships {
            replace.push(Section::Relationships {
                value: relationships.clone(),
            });
        }
        if from.processing != *processing {
            replace.push(Section::Processing {
                value: processing.clone(),
            });
        }
        if from.costs != *costs {
            replace.push(Section::Costs {
                value: costs.clone(),
            });
        }
        if from.pending != *pending {
            replace.push(Section::Pending {
                value: pending.clone(),
            });
        }
        if from.history != *history {
            replace.push(Section::History {
                value: history.clone(),
            });
        }
        if from.remembered != *remembered {
            replace.push(Section::Remembered {
                value: remembered.clone(),
            });
        }
        Self {
            upsert,
            remove,
            replace,
        }
    }

    /// Whether the two boards were equal.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.upsert.is_empty() && self.remove.is_empty() && self.replace.is_empty()
    }

    /// Apply these changes to the board they were taken from.
    ///
    /// # Errors
    /// A removed handle is not on the board, or a replaced player's seat is not; the board
    /// is then left partly changed and must not be used.
    pub fn apply(self, board: &mut BattleObservation) -> Result<(), BoardMismatch> {
        let Self {
            upsert,
            remove,
            replace,
        } = self;
        for handle in &remove {
            board.objects.remove(handle).ok_or(BoardMismatch)?;
        }
        board.objects.extend(upsert);
        for section in replace {
            match section {
                Section::Turn { value } => board.turn = value,
                Section::Attack { value } => board.attack = value,
                Section::Player { value } => {
                    let slot = board
                        .players
                        .iter_mut()
                        .find(|player| player.seat == value.seat)
                        .ok_or(BoardMismatch)?;
                    *slot = *value;
                }
                Section::Relationships { value } => board.relationships = value,
                Section::Processing { value } => board.processing = value,
                Section::Costs { value } => board.costs = value,
                Section::Pending { value } => board.pending = value,
                Section::History { value } => board.history = value,
                Section::Remembered { value } => board.remembered = value,
            }
        }
        Ok(())
    }
}

/// One seat's complete board as its ordered updates rebuild it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SeatBoard {
    held: Option<(Nat, BattleObservation)>,
}

impl SeatBoard {
    /// A seat that has received no update yet.
    #[must_use]
    pub const fn new() -> Self {
        Self { held: None }
    }

    /// The complete board after the last update taken in, if any.
    #[must_use]
    pub fn board(&self) -> Option<&BattleObservation> {
        self.held.as_ref().map(|(_, board)| board)
    }

    /// Take in this seat's next update and return the complete board after it.
    ///
    /// # Errors
    /// A delta names another update than the last one taken in, or does not apply to its
    /// board. The held board is then dropped; only a baseline restores it.
    pub fn absorb(&mut self, update: &BattleUpdate) -> Result<&BattleObservation, BoardMismatch> {
        let held = match &update.board {
            BoardDelivery::Baseline { observation } => (**observation).clone(),
            BoardDelivery::Delta { since, changes } => {
                let Some((seq, mut board)) = self.held.take() else {
                    return Err(BoardMismatch);
                };
                if seq != *since || board.viewer != update.viewer {
                    return Err(BoardMismatch);
                }
                changes.clone().apply(&mut board)?;
                board
            }
        };
        Ok(&self.held.insert((update.update_seq, held)).1)
    }

    /// [`Self::absorb`], returning the update with its board delivered whole: what a
    /// consumer that reads complete boards keeps.
    ///
    /// # Errors
    /// As [`Self::absorb`].
    pub fn resolve(&mut self, update: &BattleUpdate) -> Result<BattleUpdate, BoardMismatch> {
        let observation = Box::new(self.absorb(update)?.clone());
        Ok(BattleUpdate {
            board: BoardDelivery::Baseline { observation },
            ..update.clone()
        })
    }
}

impl BattleUpdate {
    /// The complete board, when this update delivers it whole.
    #[must_use]
    pub fn observation(&self) -> Option<&BattleObservation> {
        match &self.board {
            BoardDelivery::Baseline { observation } => Some(observation),
            BoardDelivery::Delta { .. } => None,
        }
    }
}
