//! Self-play over the local battle host.
//!
//! Decks are drawn at random from every admitted printing, or by weight from a deck list.
//! Both seats submit contract [`commands`](sve_battle_contract::Command) through the same
//! projection, decoding and rules path as the browser Worker. By default the two seats
//! draw their answers from one random stream. A [`baseline`] can specify the decks, seeds
//! and a [`strategy`] for each seat. A [`schedule`] compares two strategies over paired
//! matches on decks drawn from a dated [`deck_pool`], and a [`contest`] sealed in advance
//! judges schedules by the [`strength`] statistics of their pair reports. Replay submits the
//! recorded commands or checks that the named strategies give those same commands again.

#![expect(
    clippy::multiple_crate_versions,
    reason = "The engine's dependencies already pull two syn and getrandom generations."
)]

extern crate alloc;

pub mod arena;
pub mod baseline;
pub mod check;
pub mod cli;
pub mod code;
pub mod contest;
pub mod deck_pool;
pub mod export;
pub mod lineup;
pub mod play;
pub mod pool;
pub mod published;
pub mod report;
pub mod schedule;
pub mod strategy;
pub mod strength;
pub mod usage;
