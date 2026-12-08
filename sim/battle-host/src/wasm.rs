//! Browser Worker bindings. Every call is synchronous; the Worker queues commands so
//! exactly one runs at a time. Seat names and messages are validated by the session, so
//! a malformed call stops interaction instead of throwing past it.

use crate::load::PreparedBattle;
use crate::session::{Delivery, LocalSession};
use crate::wire::{RequestId, Seat, seat_named, viewer_of};
use core::fmt;
use sve_engine::game::player::Hypothesis as Assumed;
use sve_engine::policy::{Budget, Roster, Strategy};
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

    /// The id of the question the named seat may answer now, if any. A strategy seat is sent
    /// no updates, so the Worker learns from this when to consult its strategy.
    pub fn question(&self, seat: &str) -> Option<String> {
        let seat = seat_named(seat)?;
        self.inner.question(seat).map(|id| id.as_str().to_owned())
    }

    /// Let `strategy` answer the named seat's open question in that seat's place.
    ///
    /// Returns `{sent, deliveries}` as JSON: `sent` is the strategy's command, or `null` when
    /// the strategy was not asked, and `deliveries` are as from `submit`.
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
    /// The basic policy for the named seat, as used by the selfplay replay script.
    ///
    /// # Errors
    /// Throws `format` for an unknown seat name.
    pub fn basic(seat: &str) -> Result<Self, JsError> {
        Self::create(seat, "basic", None, 0, "{}")
    }

    /// The random policy for the named seat, with its own strategy seed.
    ///
    /// # Errors
    /// Throws `format` for an unknown seat name.
    pub fn random(seat: &str, seed: u64) -> Result<Self, JsError> {
        Self::create(seat, "random", None, seed, "{}")
    }

    /// The roster strategy `kind` for the seat named `seat`, supposing hidden cards from
    /// `hypothesis` when the kind supposes any, within `budget`, a JSON object of the limits
    /// to lower. `seed` must be the seat's own strategy seed, never the match's private seed.
    ///
    /// # Errors
    /// Throws `format` for an unknown seat or kind, or a budget the kind does not allow.
    pub fn create(
        seat: &str,
        kind: &str,
        hypothesis: Option<Hypothesis>,
        seed: u64,
        budget: &str,
    ) -> Result<Self, JsError> {
        let seat = seat_named(seat).ok_or_else(|| JsError::new("format"))?;
        let roster = Roster::named(kind).ok_or_else(|| JsError::new("format"))?;
        let budget = Budget::parse(budget).map_err(|_error| JsError::new("format"))?;
        let assumed = hypothesis.map(|hypothesis| hypothesis.inner);
        let inner = roster
            .seat_within(viewer_of(seat), assumed, seed, &budget)
            .map_err(|_error| JsError::new("format"))?;
        Ok(Self { inner })
    }

    /// Whether the roster strategy `kind` supposes hidden cards, and so needs a hypothesis
    /// to play as it is named. False for an unknown kind.
    pub fn supposes(kind: &str) -> bool {
        Roster::named(kind).is_some_and(Roster::supposes)
    }
}

/// What a seat's strategy may assume of the cards it cannot see.
#[wasm_bindgen]
pub struct Hypothesis {
    inner: Assumed,
}

impl fmt::Debug for Hypothesis {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The assumed lists are public, but nothing a strategy keeps is printed.
        f.debug_struct("Hypothesis").finish_non_exhaustive()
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

    /// What a seat's strategy may assume: two deck lists in seat order, `[P1, P2]` as in the
    /// setup's `decks`, admitted from these public assets alone.
    ///
    /// # Errors
    /// Throws the host's stable code for a malformed or inadmissible list.
    pub fn assume(&self, decks: &str) -> Result<Hypothesis, JsError> {
        self.inner
            .assume(decks)
            .map(|inner| Hypothesis { inner })
            .map_err(|error| JsError::new(error.code()))
    }
}
