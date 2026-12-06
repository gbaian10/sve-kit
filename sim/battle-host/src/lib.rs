//! Local battle host shared by the browser Worker (WASM) and native tests.
//!
//! One engine authority, one ordered channel per player seat, policy seats answered
//! inside the host, and a strategy consulted in a player seat's place.
//! Every message in [`wire`] is the battle contract's.

#![expect(
    clippy::multiple_crate_versions,
    reason = "The engine's dependencies already pull two syn and getrandom generations."
)]

extern crate alloc;

pub mod load;
pub mod session;
#[cfg(target_arch = "wasm32")]
pub mod wasm;
pub mod wire;

pub use session::{Consulted, Delivery, LocalSession, SeatControl};
