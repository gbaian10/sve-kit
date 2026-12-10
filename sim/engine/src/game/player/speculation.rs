//! A hypothetical copy of a position, made of what one seat may know.
//!
//! A position has one only where its seat chooses a main action. The rules then hold no
//! procedure, so what the seat cannot know is which card is where and what chance will bring.
//! Every card the seat can locate stays in its known zone. A card it cannot locate is dealt again: the
//! seat's own among the places they occupy, the other seat's from a deck the seat assumes. The
//! copy draws from its own random stream and installs the effects admitted for the assumed decks.

use super::observation::{card_state_visible, seat};
use super::{AdmissionGapReason, Input, PlayerDeck, QuestionShape, Viewer};
use crate::catalog::{Catalog, PrintingSlot, SelectedEffects, same_sources};
use crate::game::object_state::{Flag, ObjectState, ObjectText};
use crate::game::object_table::ObjectSlot;
use crate::game::player_state::{Member, Seat, Zone};
use crate::game::replay::Coordinates;
use crate::game::{Game, Object, internal, other};
use crate::random::Random;
use crate::{EngineFailure, Result, invalid};
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::sync::Arc;
use core::fmt;
use core::result;

#[cfg(test)]
mod deferred_answers;
#[cfg(test)]
mod fault_rollback;

#[cfg(all(test, feature = "runner"))]
#[path = "../../../tests/selfplay/speculation.rs"]
mod tests;

#[derive(Clone)]
struct AssumedCard {
    number: String,
    slot: Option<PrintingSlot>,
}

#[derive(Clone, Default)]
struct Lists {
    main: Vec<AssumedCard>,
    evolve: Vec<AssumedCard>,
}

/// What a seat assumes of the cards it cannot see: two deck lists in seat order, its own and
/// the one it supposes the other seat plays, with the effects of every card they reach.
///
/// It is prepared from the public catalogue alone and serves any number of hypothetical
/// copies. The order of a list means nothing, only how many copies of each card it holds.
#[derive(Clone)]
pub struct Hypothesis {
    catalogue: Arc<Catalog>,
    runtime: internal::CardRuntime,
    lists: [Lists; 2],
}

impl fmt::Debug for Hypothesis {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Hypothesis").finish_non_exhaustive()
    }
}

/// Why two assumed decks cannot serve a hypothetical copy.
#[derive(Debug, thiserror::Error)]
pub enum HypothesisError {
    /// These listed cards, or cards they create, cannot enter a strict game.
    #[error("the assumed decks reach cards that cannot be admitted")]
    Unadmitted(Vec<String>),
    /// The selection is damaged or was accepted for other inputs.
    #[error("the assumed decks could not be prepared")]
    Selection(#[from] EngineFailure),
}

/// Why a position has no hypothetical copy for a seat.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SpeculationError {
    /// The stop was given no position to copy.
    #[error("this stop cannot be speculated on")]
    Unavailable,
    /// The hypothesis was not prepared from the catalogue this game runs on, so its cards,
    /// rules or effects may be another version's. Prepare it from the same loaded sources.
    #[error("the hypothesis was prepared from other sources")]
    Foreign,
    /// The seat is not choosing a main action, so the rules are part-way through a procedure:
    /// an opening, a play being declared, an effect resolving, a response window. What a
    /// procedure already holds of the other seat's cannot be left out of a copy.
    #[error("the seat is not choosing a main action")]
    Unsettled,
    /// Cards the seat can see, or holds in its own deck, that the hypothesis admits no
    /// effects for. Prepare one whose lists include them.
    #[error("the hypothesis lacks cards this seat knows")]
    Unassumed(Vec<String>),
    /// The assumed deck has no card to stand for a hidden one.
    #[error("the assumed deck is empty")]
    Empty,
    /// The position cannot be copied; why stays with the authority.
    #[error("the position cannot be copied")]
    Position,
}

impl Hypothesis {
    /// Admit two assumed decks, in seat order, from a selection of the public catalogue such as
    /// [`Game::select_snapshot_decks`] gives for the same two decks.
    ///
    /// Construction limits are not applied: a list may add every card the other seat has
    /// shown to the deck supposed for it.
    ///
    /// # Errors
    /// A listed card or one it creates cannot enter a strict game, or the selection is damaged.
    pub fn new(
        selected: &SelectedEffects,
        decks: &[PlayerDeck; 2],
    ) -> result::Result<Self, HypothesisError> {
        let (probe, report) = Game::prepare_strict_player_decks(selected, decks)?;
        let refused: BTreeSet<_> = [Viewer::P1, Viewer::P2]
            .into_iter()
            .flat_map(|viewer| report.gaps(viewer))
            .filter(|gap| gap.reason != AdmissionGapReason::DeckRuleViolation)
            .map(|gap| gap.card_no.clone())
            .collect();
        if !refused.is_empty() {
            return Err(HypothesisError::Unadmitted(refused.into_iter().collect()));
        }
        Ok(Self {
            catalogue: Arc::clone(&selected.catalogue),
            runtime: probe.card_runtime.into_inner(),
            lists: decks.each_ref().map(|deck| {
                // Sorted, so two lists of the same cards deal the same hypothetical copies.
                let sorted = |cards: &[String]| {
                    let mut cards = cards.to_vec();
                    cards.sort_unstable();
                    cards
                        .into_iter()
                        .map(|number| AssumedCard {
                            slot: selected.catalogue.printing_slot(&number),
                            number,
                        })
                        .collect()
                };
                Lists {
                    main: sorted(&deck.main),
                    evolve: sorted(&deck.evolve),
                }
            }),
        })
    }

    fn list(&self, owner: &str, evolve: bool) -> &[AssumedCard] {
        let [first, second] = &self.lists;
        let lists = if owner == "P1" { first } else { second };
        if evolve { &lists.evolve } else { &lists.main }
    }
}

impl Game {
    /// A copy of this position as `viewer` may suppose it, on its own random stream.
    pub(crate) fn hypothetical(
        &self,
        viewer: Viewer,
        hypothesis: &Hypothesis,
        seed: u64,
    ) -> result::Result<Self, SpeculationError> {
        if self.player_fault.is_some() {
            return Err(SpeculationError::Position);
        }
        if !self.chooses_main_action(viewer) {
            return Err(SpeculationError::Unsettled);
        }
        if !same_sources(&self.catalog, &hypothesis.catalogue) {
            return Err(SpeculationError::Foreign);
        }
        let mut copy = self.clone();
        copy.replay = Coordinates::for_deal(self);
        copy.emitted.clear();
        copy.player_events = super::events::Journal::silent();
        copy.player_notices = super::notices::Notices::default();
        #[cfg(feature = "runner")]
        drop(copy.referee_events.take());
        copy.state.rng = Random::speculative(seed);
        copy.clear_random_scripts();
        copy.deal_opposing_hand_order(viewer);
        let dealt =
            copy.deal_hidden_cards(viewer, hypothesis)
                .map_err(|failure| match failure {
                    Dealing::Empty => SpeculationError::Empty,
                    Dealing::Engine(_private) => SpeculationError::Position,
                })?;
        if !copy.release_cost_origins() {
            return Err(SpeculationError::Position);
        }
        let unassumed: BTreeSet<_> = copy
            .objects_to_validate()
            .filter(|object| !copy.assumed_admits(&hypothesis.runtime, &object.id))
            .map(|object| object.card.clone())
            .collect();
        if !unassumed.is_empty() {
            return Err(SpeculationError::Unassumed(unassumed.into_iter().collect()));
        }
        copy.adopt_assumed_cards(&hypothesis.runtime, &dealt)
            .and_then(|()| copy.rebuild_speculative_knowledge(viewer))
            .map_err(|_private| SpeculationError::Position)?;
        if let Some(opponent) = Seat::parse(other(seat(viewer))) {
            // The list the other seat really plays, kept for the referee's view alone.
            copy.state.players.get_mut(opponent).deck_list = Arc::new(serde_json::Value::Null);
        }
        Ok(copy)
    }

    /// Whether `viewer` is choosing a main action. The rules ask for one only with nothing under
    /// way: no opening, no declaration, no resolution, no trigger waiting, no response window.
    fn chooses_main_action(&self, viewer: Viewer) -> bool {
        let Input::Question(question) = self.input(viewer) else {
            return false;
        };
        question.actor == viewer
            && matches!(question.shape, QuestionShape::ActionWindow(_))
            && self.typed.is_none()
            && self.prepared.is_empty()
            && self.player_evolution.is_none()
            && self.internal_card_stage().is_none()
    }

    /// A seat can track a card in the other hand without knowing its slot. Assign those
    /// slots on the deal's stream before other hidden places receive their cards.
    fn deal_opposing_hand_order(&mut self, viewer: Viewer) {
        let own = seat(viewer);
        let state = &mut *self.state;
        let Some(known) = state.knowledge.get(own) else {
            return;
        };
        let Some(opponent) = Seat::parse(other(own)) else {
            return;
        };
        let Some(hand) = state.players.get_mut(opponent).zones.get_mut(Zone::Hand) else {
            return;
        };
        if hand.len() > 1
            && hand
                .iter()
                .filter_map(Member::id)
                .any(|id| known.knows_location(&state.objects, id))
        {
            hand.sort_by_cached_key(|card| known.handle(&state.objects, card.id()?));
            state.rng.fork("opposing-hand-slots").shuffle(hand);
        }
    }

    /// Deal again every card `viewer` cannot locate, by zone position so that the result does
    /// not depend on which hidden object held which card. Objects keep their identities and
    /// places, so everything the rules froze about a place still names it.
    fn deal_hidden_cards(
        &mut self,
        viewer: Viewer,
        hypothesis: &Hypothesis,
    ) -> result::Result<Vec<Arc<str>>, Dealing> {
        let own = seat(viewer);
        let mut places = BTreeMap::<(&str, bool), Vec<ObjectSlot>>::new();
        for player in Seat::ALL {
            for zone in Zone::ALL {
                if zone == Zone::Void {
                    continue;
                }
                let members = self.zone(player.name(), zone.name());
                if members.iter().any(|member| member.id().is_none()) {
                    return Err(Dealing::Engine(EngineFailure::Unsupported(
                        "anonymous cards have no hypothetical copy".into(),
                    )));
                }
                // An unknown member fails here, as reading its object used to.
                let slots = members
                    .iter()
                    .filter_map(|member| member.slot(&self.state.objects))
                    .collect::<Result<Vec<_>>>()?;
                for slot in slots {
                    let object = self.object(slot)?;
                    if self.player_knows_slot(viewer, slot) {
                        if !card_state_visible(viewer, object) {
                            let id = Arc::clone(self.object_key(slot)?);
                            self.restore_known_face(viewer, &id)?;
                        }
                        continue;
                    }
                    let owner = if object.owner == own { own } else { other(own) };
                    places
                        .entry((owner, zone == Zone::EvolveDeck))
                        .or_default()
                        .push(slot);
                }
            }
        }
        let mut deal = self.state.rng.fork("hidden-cards");
        let mut dealt = Vec::new();
        for ((owner, evolve), slots) in places {
            if owner == own {
                // The seat knows which of its cards are out of sight, not where each one is.
                let mut cards = slots
                    .iter()
                    .map(|&slot| self.object(slot).map(|object| object.card.clone()))
                    .collect::<Result<Vec<_>>>()?;
                cards.sort_unstable();
                deal.shuffle(&mut cards);
                for (slot, card) in slots.into_iter().zip(cards) {
                    dealt.push(Arc::clone(self.object_key(slot)?));
                    let printing = self.catalog.printing_slot(&card);
                    self.place_card_at(slot, card, printing, 0, false)?;
                }
            } else {
                let list = hypothesis.list(owner, evolve);
                let cards = self.assumed_cards(viewer, owner, list, slots.len(), &mut deal)?;
                for (slot, card) in slots.into_iter().zip(cards) {
                    dealt.push(Arc::clone(self.object_key(slot)?));
                    self.place_card_at(slot, card.number.clone(), card.slot, 0, false)?;
                }
            }
        }
        Ok(dealt)
    }

    /// `count` cards for the hidden cards of `owner`: its assumed list less every copy
    /// `viewer` can locate, dealt in random order.
    fn assumed_cards<'list>(
        &self,
        viewer: Viewer,
        owner: &str,
        list: &'list [AssumedCard],
        count: usize,
        deal: &mut Random,
    ) -> result::Result<Vec<&'list AssumedCard>, Dealing> {
        if list.is_empty() {
            return Err(Dealing::Empty);
        }
        let mut pool: Vec<_> = list.iter().collect();
        for (slot, key, object) in self.state.objects.iter_slots() {
            if object.owner != owner {
                continue;
            }
            let known = if key == object.id {
                self.player_knows_slot(viewer, slot)
            } else {
                // A restored object's embedded ID can name a different table entry.
                self.player_knows_object(viewer, &object.id)
            };
            if known && let Some(index) = pool.iter().position(|card| card.number == object.card) {
                pool.remove(index);
            }
        }
        deal.shuffle(&mut pool);
        // A seat that assumed fewer cards than are hidden is dealt its list again.
        while pool.len() < count {
            let start = pool.len();
            pool.extend(list);
            deal.shuffle(pool.split_at_mut(start).1);
        }
        pool.truncate(count);
        Ok(pool)
    }

    /// Tracking a printing in a hidden zone does not disclose its posture, counters or effects.
    fn restore_known_face(&mut self, viewer: Viewer, id: &str) -> Result<()> {
        let visible = self.observed_card(viewer, id)?;
        let face = usize::try_from(visible.physical.face).map_err(invalid)?;
        let place = self.locate(id)?;
        let card = &visible.physical.card;
        let printing = self.catalog.printing_slot(card);
        self.place_card_at(place, card.clone(), printing, face, visible.face_up)?;
        if self.object_type(id)? != visible.properties.kind {
            self.object_mut(id)?
                .state
                .set_text(ObjectText::CardType, &visible.properties.kind);
        }
        if self.observed_card(viewer, id)? != visible {
            return Err(invalid(
                "unsupported visible characteristics in a hidden zone",
            ));
        }
        Ok(())
    }

    fn object_key(&self, slot: ObjectSlot) -> Result<&Arc<str>> {
        self.state
            .objects
            .key_at(slot)
            .ok_or_else(|| invalid("unknown object slot"))
    }

    /// The holder and zone belong to the place. The face and state belong to the card dealt there.
    fn place_card_at(
        &mut self,
        place: ObjectSlot,
        card: String,
        printing: Option<PrintingSlot>,
        face: usize,
        face_up: bool,
    ) -> Result<()> {
        let printed = self.catalog.printed_face(printing, &card, face)?;
        let mut card_state = ObjectState::new(face, printed.power, printed.hp)?;
        card_state.set_flag(Flag::FaceUp, face_up);
        let id = Arc::clone(self.object_key(place)?);
        let id = id.as_ref();
        // The dealt card replaces everything but the place, so the old card is never copied.
        self.state
            .objects
            .replace_at(place, |old| Object {
                id: old.id.clone(),
                card,
                printing_slot: printing,
                owner: old.owner.clone(),
                controller: old.controller.clone(),
                zone: old.zone.clone(),
                generation: old.generation,
                state: card_state,
                copied_characteristics: None,
            })
            .ok_or_else(|| invalid(format!("unknown object: {id}")))?;
        let state = &mut self.state;
        state.ir_cost.remove(id);
        // Forks share these tables: only an actual removal unshares them.
        if state.ir_numeric.contains_key(id) {
            Arc::make_mut(&mut state.ir_numeric).remove(id);
        }
        if state.ir_keywords.contains_key(id) {
            Arc::make_mut(&mut state.ir_keywords).remove(id);
        }
        state.ir_ability_suppression.remove(id);
        state.ir_drive_gained.remove(id);
        state.ir_no_leader_attack.remove(id);
        Ok(())
    }
}

enum Dealing {
    Empty,
    Engine(EngineFailure),
}

impl From<EngineFailure> for Dealing {
    fn from(failure: EngineFailure) -> Self {
        Self::Engine(failure)
    }
}
