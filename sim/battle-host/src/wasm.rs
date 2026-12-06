//! Browser Worker bindings. Every call is synchronous; the Worker queues commands so
//! exactly one runs at a time. Seat names and messages are validated by the session, so
//! a malformed call stops interaction instead of throwing past it.

use crate::load::PreparedBattle;
use crate::session::{Delivery, LocalSession};
use crate::wire::{RequestId, Seat, seat_named, viewer_of};
use core::fmt;
use sve_engine::policy::{BasicPolicy, RandomPolicy, Strategy};
use wasm_bindgen::prelude::{JsError, wasm_bindgen};

/// One local match inside the Worker.
#[wasm_bindgen]
#[derive(Debug)]
pub struct Session {
    inner: LocalSession,
}

#[wasm_bindgen]
impl Session {
    /// First baselines, as a JSON array of `{seat, message}`.
    pub fn start(&mut self) -> String {
        deliveries(&self.inner.start())
    }

    /// Process one JSON command from the seat named `seat`.
    pub fn submit(&mut self, seat: &str, message: &str) -> String {
        deliveries(&self.inner.submit_named(seat, message))
    }

    /// Resend the named seat's complete current state.
    pub fn baseline(&mut self, seat: &str) -> String {
        deliveries(&self.inner.baseline_named(seat))
    }

    /// Let `strategy` answer the named seat's open question in that seat's place.
    ///
    /// Returns `{sent, deliveries}` as JSON: `sent` is the command of a reply given in the
    /// contract's terms and `null` for a typed one, `deliveries` are as from `submit`.
    /// Returns `null` when the strategy has no answer; nothing was submitted then.
    pub fn consult(&mut self, seat: &str, request_id: &str, strategy: &mut SeatStrategy) -> String {
        let request_id = RequestId::new(request_id.to_owned());
        self.inner
            .consult_named(seat, request_id, strategy.inner.as_mut())
            // As in `deliveries`: contract messages cannot fail to serialize.
            .map_or_else(
                |_| "null".to_owned(),
                |consulted| serde_json::to_string(&consulted).unwrap_or_default(),
            )
    }
}

/// One seat's strategy, kept by the Worker for a whole match.
#[wasm_bindgen]
pub struct SeatStrategy {
    inner: Box<dyn Strategy>,
}

impl fmt::Debug for SeatStrategy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // A strategy's state is its seat's private knowledge.
        f.debug_struct("SeatStrategy").finish_non_exhaustive()
    }
}

#[wasm_bindgen]
impl SeatStrategy {
    /// The basic policy for the seat named `seat`.
    ///
    /// # Errors
    /// Throws `format` for an unknown seat name.
    pub fn basic(seat: &str) -> Result<Self, JsError> {
        let seat = seat_named(seat).ok_or_else(|| JsError::new("format"))?;
        Ok(Self {
            inner: Box::new(BasicPolicy::new(viewer_of(seat))),
        })
    }

    /// The random player drawing from the named seat's own stream of `seed`, which must not
    /// be the match's private seed.
    ///
    /// # Errors
    /// Throws `format` for an unknown seat name.
    pub fn random(seat: &str, seed: u64) -> Result<Self, JsError> {
        let seat = seat_named(seat).ok_or_else(|| JsError::new("format"))?;
        Ok(Self {
            inner: Box::new(RandomPolicy::new(seed, viewer_of(seat))),
        })
    }
}

fn deliveries(out: &[Delivery]) -> String {
    // Contract messages hold only strings, booleans and checked integers, so serialization cannot fail.
    serde_json::to_string(out).unwrap_or_default()
}

/// Reusable verified inputs for local matches in this Worker.
#[derive(Debug)]
#[wasm_bindgen]
pub struct PreparedMatch {
    inner: PreparedBattle,
}

#[wasm_bindgen]
impl PreparedMatch {
    /// Validate and prepare the assets for one snapshot.
    ///
    /// # Errors
    /// Throws the host's stable code for the failed stage.
    #[wasm_bindgen(constructor)]
    pub fn new(inputs: &str, programs: &str) -> Result<Self, JsError> {
        PreparedBattle::new(inputs, programs)
            .map(|inner| Self { inner })
            .map_err(|error| JsError::new(error.code()))
    }

    /// Start a match using the verified inputs and its own setup.
    ///
    /// # Errors
    /// Throws the stable codes in seat order for the trusted Worker to route.
    pub fn open(&self, setup: &str) -> Result<Session, JsError> {
        self.inner
            .open(setup)
            .map(|inner| Session { inner })
            .map_err(|error| {
                let codes = [Seat::P1, Seat::P2].map(|seat| error.code_for(seat));
                let message = serde_json::to_string(&codes).unwrap_or_else(|_| error.code().into());
                JsError::new(&message)
            })
    }
}
