//! A hypothetical copy runs the effects admitted for its assumed decks, never the real ones.

use super::{CardRuntime, Game};
use crate::Result;
use alloc::collections::BTreeSet;
use alloc::sync::Arc;

impl Game {
    /// Whether `assumed` can run the card `holder` is: its effects are loaded, or the real game
    /// admitted that very card as a resource without text.
    pub(in crate::game) fn assumed_admits(&self, assumed: &CardRuntime, holder: &str) -> bool {
        self.state.objects.get(holder).is_some_and(|object| {
            assumed.is_loaded(self.object_printing_slot(object))
                || self.card_runtime.resources.get(holder) == Some(&object.card)
        })
    }

    /// Run this copy on `assumed` alone. `dealt` are the holders whose cards were dealt again,
    /// so what the real game admitted for them no longer describes them.
    pub(in crate::game) fn adopt_assumed_cards(
        &mut self,
        assumed: &CardRuntime,
        dealt: &BTreeSet<String>,
    ) -> Result<()> {
        self.card_runtime.definitions = Arc::clone(&assumed.definitions);
        self.forget_stale_page_proofs();
        for holder in dealt {
            self.card_runtime.resources.remove(holder);
            self.card_runtime.unadmitted.remove(holder);
        }
        self.admit_evolution_resources()
    }
}
