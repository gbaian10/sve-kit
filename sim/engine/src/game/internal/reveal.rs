//! Public revelation is local to one resolution and one hidden location.

use super::{Execution, Game, InstructionOutcome, Result, invalid, seat_name, unsupported};
use crate::EngineFailure;
use crate::game::effects::RevealAccess;
use crate::game::object_state::Flag;
use crate::game::object_table::Locate;
use crate::game::player::Viewer;
use crate::game::player::observation::face_up;
use crate::ir::observation::{self, Consumer, LeafKind, Position, Shape};
use crate::ir::observation_selection::HandPickSeat;
use crate::ir::perspective;
use crate::ir::{
    Action, Binding, Bool, Expr, Instruction, MemberProjection, Nat, Node, NumericProperty,
    ObjectReceipt, ObjectRef, PlayerRelation, Position as DeckPosition, ReceiptId, ReceiptLocation,
    SelectionView, Selector, SnapshotId, ZoneKind,
};
use core::mem::take;

pub(super) fn entry_receipt(objects: &Selector) -> Option<ReceiptId> {
    let Selector::Filter { input, .. } = objects else {
        return None;
    };
    let Selector::ReceiptMembers {
        receipt: ObjectReceipt::Reveal { receipt },
        projection: MemberProjection::Before,
    } = input.as_ref()
    else {
        return None;
    };
    match receipt.location() {
        ReceiptLocation::Local { id } => Some(*id),
        ReceiptLocation::Iteration { .. } => None,
    }
}

pub(super) fn mask_entry(node: &mut Node) -> Result<()> {
    if let Node::Instruction { instruction } = node
        && let Action::Move {
            objects, movement, ..
        } = &mut instruction.action
        && super::movement::field_move(movement)
        && entry_receipt(objects).is_some()
    {
        let Selector::Filter {
            binding, predicate, ..
        } = objects
        else {
            return Err(invalid("checked reveal entry filter"));
        };
        super::card::selection::check_predicate(predicate, *binding, true)?;
        // Only successful public members reach the entry reader, never the sample population.
        *objects = Selector::Objects { objects: vec![] };
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub(super) struct PublicReveal {
    object: ObjectRef,
    id: String,
    controller: String,
    zone: String,
    links_location: bool,
    newly_located: Vec<String>,
    top_placement: Option<ReceiptId>,
}

pub(super) fn hand_pick_pair(objects: &Selector) -> Option<[Binding<Selector>; 2]> {
    let Selector::Union { sets } = objects else {
        return None;
    };
    let [
        Selector::Bound { reference: first },
        Selector::Bound { reference: second },
    ] = sets.as_slice()
    else {
        return None;
    };
    (first != second).then_some([*first, *second])
}

pub(super) fn check_objects(objects: &Selector) -> Result<()> {
    if matches!(objects, Selector::Bound { .. })
        || look_receipt(objects).is_some()
        || super::random_sample::receipt(objects).is_some()
        || hand_pick_pair(objects).is_some()
    {
        return Ok(());
    }
    let Selector::Zone {
        players,
        zone: ZoneKind::Hand,
        view: SelectionView::Current {},
        predicate,
        ..
    } = objects
    else {
        return Err(unsupported("direct whole-hand reveal"));
    };
    if !perspective::readable(&players.relative_to)
        || !matches!(
            players.relation,
            PlayerRelation::SelfPlayer | PlayerRelation::Opponents
        )
        || players.cardinality.minimum != Nat(1)
        || players.cardinality.maximum != Some(Nat(1))
        || **predicate != Expr::Literal(Bool(true))
    {
        return Err(unsupported("one unfiltered hand reveal"));
    }
    Ok(())
}

impl Game {
    pub(in crate::game) fn public_card_disclosure(&self, holder: impl Locate) -> Result<bool> {
        let slot = self.locate(holder)?;
        let object = self.object(slot)?;
        let id = self.slot_id(slot)?;
        if !object.state.is(Flag::PregameHidden)
            && face_up(object)?
            && matches!(
                object.zone.as_str(),
                "field"
                    | "ex"
                    | "cemetery"
                    | "banish"
                    | "resolution"
                    | "evolution"
                    | "race"
                    | "drive"
                    | "trigger"
                    | "equipment"
                    | "evolve_deck"
                    | "limit_break"
            )
        {
            return Ok(true);
        }
        if object.zone == "deck"
            && ["P1", "P2"].into_iter().all(|seat| {
                self.state.knowledge.get(seat).is_some_and(|known| {
                    known.knows_public_location(&self.state.objects, id, object.generation)
                })
            })
        {
            return Ok(true);
        }
        // Other seats' private knowledge must not change this viewer's metadata.
        let mut current = self.typed.as_deref();
        while let Some(execution) = current {
            if execution.reveals.iter().any(|reveal| {
                reveal.links_location
                    && reveal.id == id
                    && reveal.object.generation.0 == object.generation
                    && reveal.controller == object.controller
                    && reveal.zone == object.zone
            }) {
                return Ok(true);
            }
            current = execution.nested.as_ref().map(|entry| &entry.parent);
        }
        Ok(false)
    }

    pub(super) fn internal_reveal(
        &mut self,
        execution: &mut Execution,
        instruction: &Instruction,
        objects: &Selector,
    ) -> Result<()> {
        check_objects(objects)?;
        if let Some(id) = super::random_sample::receipt(objects) {
            let Some(InstructionOutcome::Sampled(members)) = execution.receipts.get(&id) else {
                return Err(invalid("missing hand sample receipt"));
            };
            let members = members.clone();
            for member in &members {
                let object = self.object(execution.object_id(*member)?)?;
                if object.generation != member.generation.0 || object.zone != "hand" {
                    return Err(unsupported(
                        "sample revelation requires the same hand generation",
                    ));
                }
            }
            return self.internal_reveal_members(execution, instruction, &members, None);
        }
        if let Some(picks) = hand_pick_pair(objects) {
            let cards = self.simultaneous_hand_picks(execution, picks)?;
            return self.internal_reveal_members(execution, instruction, &cards, None);
        }
        let (members, selected) = match objects {
            Selector::Zone { players, .. } => {
                let mut members = Vec::new();
                for player in execution.players(self, players)? {
                    for id in self.zone_ids(seat_name(player)?, "hand") {
                        members.push(execution.reference(self, id)?);
                    }
                }
                (members, false)
            }
            Selector::Bound { .. } => (execution.objects(self, objects)?, true),
            Selector::ReceiptMembers { .. } => (
                execution.observed_objects(
                    self,
                    objects,
                    execution.context.controller,
                    Consumer::Reveal,
                )?,
                true,
            ),
            _ => return Err(unsupported("whole hand reveal")),
        };
        self.internal_reveal_members(
            execution,
            instruction,
            &members,
            selected.then_some(objects),
        )
    }

    fn simultaneous_hand_picks(
        &self,
        execution: &Execution,
        picks: [Binding<Selector>; 2],
    ) -> Result<Vec<ObjectRef>> {
        let mut cards = Vec::new();
        for (reference, expected_seat) in picks
            .into_iter()
            .zip([HandPickSeat::Active, HandPickSeat::NonActive])
        {
            let wait = execution
                .targets
                .get(&reference.key())
                .ok_or_else(|| invalid("missing simultaneous hand pick"))?;
            if HandPickSeat::choice(&wait.decision) != Some(expected_seat) {
                return Err(unsupported(
                    "simultaneous reveal requires each player's own hand pick",
                ));
            }
            let chosen = execution.objects(self, &Selector::Bound { reference })?;
            if chosen.len() > 1 {
                return Err(unsupported("one revealed card per hand"));
            }
            let seat = seat_name(execution.player(self, &wait.decision.actor)?)?;
            for member in chosen {
                let object = self.object(execution.object_id(member)?)?;
                if object.generation == member.generation.0
                    && object.zone == "hand"
                    && object.controller == seat
                    && object.owner == seat
                    && !self.object_type(&object.id)?.contains("スペル")
                {
                    cards.push(member);
                }
            }
        }
        Ok(cards)
    }

    pub(super) fn internal_reveal_members(
        &mut self,
        execution: &mut Execution,
        instruction: &Instruction,
        members: &[ObjectRef],
        selected: Option<&Selector>,
    ) -> Result<()> {
        let direct_look = selected.is_some_and(|objects| look_receipt(objects).is_some());
        let mut zone = (direct_look || selected.is_none()).then_some(if direct_look {
            "deck"
        } else {
            "hand"
        });
        let mut ids = Vec::new();
        let mut current_members = Vec::with_capacity(members.len());
        let mut hand_reveals = Vec::new();
        for member in members {
            let id = execution.object_id(*member)?.to_owned();
            let object = self.object(&id)?;
            // Look choices deliberately reveal their selected card after moving it to hand.
            if selected.is_some_and(|objects| {
                object.generation != member.generation.0
                    && execution.is_private_hand_target(objects, *member)
            }) {
                continue;
            }
            let zone = *zone.get_or_insert(object.zone.as_str());
            if !matches!(zone, "hand" | "deck")
                || (direct_look && object.generation != member.generation.0)
                || object.zone != zone
                || object.controller != object.owner
                || (selected.is_some()
                    && object.controller != seat_name(execution.context.controller)?)
            {
                return Err(invalid("foreign hand reveal member"));
            }
            if zone == "deck" && !direct_look {
                let Some(objects) = selected else {
                    return Err(invalid("foreign hand reveal member"));
                };
                if !execution.is_private_look_target(objects, *member) {
                    return Err(invalid("foreign hand reveal member"));
                }
                if !self.private_look_deck_member(execution, objects, *member)? {
                    return Err(EngineFailure::AuthorizationIntegrity(
                        "selected Look reveal requires current deck authority".into(),
                    ));
                }
            }
            let current_reference = execution.reference(self, &id)?;
            if zone == "hand" && object.generation == member.generation.0 {
                hand_reveals.push((id.clone(), current_reference));
            }
            ids.push(id);
            current_members.push(current_reference);
        }
        // Revealing a private choice does not identify its original deck slot.
        let located = direct_look || zone == Some("hand");
        let top_placement = if !located && current_members.len() == 1 {
            execution.revealed_top_order(selected)
        } else {
            None
        };
        for (member, id) in current_members.iter().zip(&ids) {
            self.internal_record_reveal(execution, *member, id, located, top_placement)?;
        }
        let before = SnapshotId(self.state.ir_epoch.value());
        let access = if located {
            RevealAccess::GrantLocation
        } else {
            RevealAccess::PrivateLookChoice
        };
        self.reveal(&ids, "all", &execution.frame(), access)?;
        self.internal_hand_reveal_events(&hand_reveals, execution, before)?;
        execution.record_notice(
            self,
            &[Viewer::P1, Viewer::P2],
            super::NoticeKind::TemporaryReveal,
            &ids,
        )?;
        execution.receipts.insert(
            instruction.receipt,
            InstructionOutcome::Revealed(current_members),
        );
        Ok(())
    }

    /// Every player still knows where this card is, as after a public reveal.
    pub(super) fn publicly_located(&self, id: &str) -> bool {
        ["P1", "P2"].iter().all(|viewer| {
            self.state
                .knowledge
                .get(viewer)
                .is_some_and(|known| known.knows_location(&self.state.objects, id))
        })
    }

    pub(super) fn internal_record_reveal(
        &self,
        execution: &mut Execution,
        reference: ObjectRef,
        id: &str,
        located: bool,
        top_placement: Option<ReceiptId>,
    ) -> Result<()> {
        let object = self.object(id)?;
        if object.generation != reference.generation.0
            || !matches!(object.zone.as_str(), "hand" | "deck")
        {
            return Err(invalid("current hidden reveal generation"));
        }
        let newly_located = ["P1", "P2"]
            .into_iter()
            .filter(|viewer| {
                located
                    && self
                        .state
                        .knowledge
                        .get(viewer)
                        .is_none_or(|known| !known.knows_location(&self.state.objects, id))
            })
            .map(str::to_owned)
            .collect();
        execution.reveals.push(PublicReveal {
            object: reference,
            id: id.to_owned(),
            controller: object.controller.clone(),
            zone: object.zone.clone(),
            links_location: located,
            newly_located,
            top_placement,
        });
        Ok(())
    }

    pub(super) fn internal_reveal_expiry(&mut self, execution: &mut Execution, end: bool) {
        let mut active = Vec::new();
        for grant in take(&mut execution.reveals) {
            let Some(current) = self.state.objects.get(&grant.id) else {
                for viewer in grant.newly_located {
                    let state = &mut *self.state;
                    if let Some(known) = state.knowledge.get_mut(&viewer) {
                        known.forget_location(&state.objects, &grant.id);
                    }
                }
                continue;
            };
            let same_location = current.generation == grant.object.generation.0
                && current.controller == grant.controller
                && current.zone == grant.zone;
            if !end && same_location {
                active.push(grant);
                continue;
            }
            if matches!(current.zone.as_str(), "hand" | "deck" | "evolve_deck") {
                let owner = current.owner.clone();
                let own_hand = current.zone == "hand";
                for viewer in grant.newly_located {
                    if own_hand && viewer == owner {
                        continue;
                    }
                    let state = &mut *self.state;
                    if let Some(known) = state.knowledge.get_mut(&viewer) {
                        // Remember the printed card, but never locate its later private slot.
                        known.forget_location(&state.objects, &grant.id);
                    }
                }
            }
        }
        execution.reveals = active;
    }
}

pub(super) fn look_receipt(objects: &Selector) -> Option<ReceiptId> {
    if let Some(Shape::Leaf(observation::Leaf {
        kind: LeafKind::Look(receipt),
        ..
    })) = observation::classify(objects, Consumer::Reveal, Position::Input)
        && let ReceiptLocation::Local { id } = receipt.location()
    {
        Some(*id)
    } else {
        None
    }
}

pub(super) fn look_sum(objects: &Selector, property: NumericProperty) -> Option<ReceiptId> {
    if matches!(
        property,
        NumericProperty::Cost | NumericProperty::OriginalCost
    ) {
        look_receipt(objects)
    } else {
        None
    }
}

impl Execution {
    fn revealed_top_order(&self, selection: Option<&Selector>) -> Option<ReceiptId> {
        let Node::Instruction { instruction } = self.todo.front()?.node()? else {
            return None;
        };
        let Action::Order {
            cards,
            destinations,
            ..
        } = &instruction.action
        else {
            return None;
        };
        let [placement] = destinations.as_slice() else {
            return None;
        };
        // The public result follows only when the next instruction places this exact choice.
        (instruction.precondition.is_none()
            && Some(cards) == selection
            && placement.position == DeckPosition::Top {})
        .then_some(instruction.receipt)
    }

    pub(super) fn reveals_top_placement(&self, receipt: ReceiptId, member: ObjectRef) -> bool {
        self.reveals
            .iter()
            .any(|grant| grant.object == member && grant.top_placement == Some(receipt))
    }

    pub(super) fn public_look_objects(
        &self,
        game: &Game,
        objects: &Selector,
    ) -> Result<Vec<ObjectRef>> {
        let id = look_receipt(objects).ok_or_else(|| unsupported("public look receipt"))?;
        let Some(InstructionOutcome::Look(outcome)) = self.receipts.get(&id) else {
            return Err(invalid("missing public look"));
        };
        if self.look_viewers.get(&id) != Some(&self.context.controller) {
            return Err(EngineFailure::AuthorizationIntegrity(
                "foreign public look".into(),
            ));
        }
        let members: Vec<_> = outcome.looked.iter().map(|view| view.object).collect();
        let published = self.receipts.values().any(|result| {
            matches!(result, InstructionOutcome::Revealed(revealed) if revealed == &members)
        });
        if !published {
            return Err(EngineFailure::AuthorizationIntegrity(
                "look was not revealed".into(),
            ));
        }
        for member in &members {
            let object = game.object(self.object_id(*member)?)?;
            if object.generation != member.generation.0
                || object.zone != "deck"
                || object.owner != seat_name(self.context.controller)?
                || object.controller != object.owner
            {
                return Err(unsupported("stale public look member"));
            }
        }
        Ok(members)
    }

    pub(super) fn public_look_sum(
        &self,
        game: &Game,
        objects: &Selector,
        property: NumericProperty,
    ) -> Result<i64> {
        look_sum(objects, property).ok_or_else(|| unsupported("public look cost"))?;
        super::aggregates::checked_sum(
            self.public_look_objects(game, objects)?
                .into_iter()
                .map(|member| {
                    super::aggregates::numeric_value(game, self.object_id(member)?, property)
                }),
            "revealed cost overflow",
        )
    }

    pub(super) fn public_look_member(
        &self,
        game: &Game,
        objects: &Selector,
        member: ObjectRef,
    ) -> Result<bool> {
        if look_receipt(objects).is_none() {
            return Ok(false);
        }
        let members = self.public_look_objects(game, objects)?;
        let id = self.object_id(member)?;
        Ok(members.contains(&member)
            && ["P1", "P2"].iter().all(|seat| {
                game.state
                    .knowledge
                    .get(seat)
                    .is_some_and(|known| known.knows_location(&game.state.objects, id))
            }))
    }
}
