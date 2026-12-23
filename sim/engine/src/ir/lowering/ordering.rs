use super::super::trigger_restrictions;
use super::super::{
    DecisionId, Effect, MemberProjection, MoveDestination, MoveReason, MoveSpec, MovementEvent,
    MovementReceipt, ObjectOperand, ObjectReceipt, OwnerZone, Placement, Position, PositiveNat,
    Posture, ReceiptReference, Visibility,
};
use super::{
    Action, BodyContext, Cardinality, FieldOutputKind, LoweringError, Nat, PlayerRef,
    PlayerRelation, PlayerSet, ReceiptId, Selector, TextQuantifier, ZoneKind, ast, unsupported,
};
use core::num::NonZeroU64;

#[derive(Clone, Copy)]
enum ObservationUse {
    Shuffle,
    Order,
    OrderRemainder,
    Move,
    Remainder,
}

impl BodyContext<'_> {
    pub(super) fn look_remainder_actor(&self, step: &ast::Step) -> Option<PlayerRef> {
        let ast::Step::Move(ast::Move {
            r#ref: Some(ast::MoveObjects::Observed(observed)),
            to: ast::Destination::Cemetery,
            ..
        }) = step
        else {
            return None;
        };
        let ast::Observation::Binding(name) = &observed.r#in else {
            return None;
        };
        // The viewer retains authority over its own Look remainder across player stages.
        self.local.look_viewers.get(name).cloned()
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Observation bindings are validated in one place before entering the current scope."
    )]
    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "A step must explicitly grant permission before its receipt becomes readable."
    )]
    pub(super) fn remember(
        &mut self,
        step: &ast::Step,
        receipt: ReceiptId,
        action: &Action,
        path: &str,
    ) -> Result<(), LoweringError> {
        if let ast::Step::RevealUntil(value) = step {
            return super::reveal_until::remember(self, value, receipt, path);
        }
        if let ast::Step::Discard(value) = step
            && let Some(name) = &value.result
        {
            let random_one = value.random == Some(true)
                && value.fixed_n() == Some(1)
                && match &value.who {
                    None | Some(ast::Side::Controller) => true,
                    Some(ast::Side::Bound(player)) => {
                        self.players.get(player).copied() == self.procedure_player
                            && self.procedure_player.is_some()
                    }
                    Some(ast::Side::Opponent | ast::Side::All) => false,
                };
            if (!random_one
                && (!matches!(value.who, None | Some(ast::Side::Controller))
                    || value.random == Some(true)))
                || value.all.is_some()
            {
                return Err(unsupported(path));
            }
            // A count read on resolution has no fixed upper bound, like an any-number discard.
            let maximum = match (&value.any, &value.n) {
                (Some(_), None) | (None, Some(ast::DiscardCount::Number(_))) => None,
                (None, Some(ast::DiscardCount::Fixed(1))) => Some(Nat(1)),
                (None, None)
                    if value
                        .reference
                        .as_ref()
                        .is_some_and(|reference| self.local.hand_targets.contains(reference)) =>
                {
                    None
                }
                _ => return Err(unsupported(path)),
            };
            return super::payment::record_discard(
                self,
                name,
                receipt,
                Cardinality {
                    minimum: Nat(0),
                    maximum,
                },
                path,
            );
        }
        if let ast::Step::Move(value) = step
            && matches!(value.to, ast::Destination::Field)
            && let Some(name) = &value.result
        {
            self.local.field_outputs.insert(
                name.clone(),
                super::FieldOutput {
                    receipt: MovementReceipt::Move {
                        receipt: ReceiptReference::new(receipt),
                    },
                    kind: match &value.r#ref {
                        Some(ast::MoveObjects::Field(ast::Objects::This(_))) => {
                            FieldOutputKind::ReturnedSource
                        }
                        Some(ast::MoveObjects::Field(ast::Objects::Bound(target)))
                            if self.local.evolution_targets.get(target)
                                == Some(&ZoneKind::Cemetery) =>
                        {
                            FieldOutputKind::SingleFollower
                        }
                        Some(ast::MoveObjects::Field(ast::Objects::Bound(target)))
                            if self.local.observed_targets.contains(target) =>
                        {
                            FieldOutputKind::ObservedSelection
                        }
                        _ => FieldOutputKind::Other,
                    },
                },
            );
        }
        if let ast::Step::Move(value) = step
            && matches!(value.to, ast::Destination::Ex)
            && let Some(name) = &value.result
        {
            self.local.ex_outputs.insert(
                name.clone(),
                Selector::MoveAfter {
                    receipt: MovementReceipt::Move {
                        receipt: ReceiptReference::new(receipt),
                    },
                    permission: super::super::FollowPermission::SameEffectExplicitReference {},
                },
            );
        }
        if let ast::Step::Move(value) = step
            && value.result.is_some()
            && (value.top.is_some()
                || matches!(&value.r#ref, Some(ast::MoveObjects::Field(ast::Objects::Bound(name)))
                    if self.local.observed_targets.contains(name)))
        {
            self.receipt_reads.deck_moves.insert(receipt);
            if matches!(value.to, ast::Destination::Cemetery)
                && matches!(
                    value.top.as_ref().map(|top| &top.who),
                    Some(ast::DeckHolder::Side(ast::LeaderSide::Controller))
                )
            {
                self.receipt_reads.deck_cemetery.insert(receipt);
            }
        }
        if super::super::receipt_reads::field_cemetery(action) {
            self.receipt_reads.field_cemetery.insert(receipt);
        }
        if let ast::Step::Move(value) = step
            && value.result.is_some()
            && self.single_follower_burial(value)
        {
            self.receipt_reads.buried_followers.insert(receipt);
        }
        let saved = match step {
            ast::Step::FlipDown(
                ast::FlipDown::Selected(ast::ObjectAction::Long {
                    result: Some(name), ..
                })
                | ast::FlipDown::Public {
                    result: Some(name), ..
                },
            ) => Some((
                name,
                ObjectReceipt::Flip {
                    receipt: ReceiptReference::new(receipt),
                },
            )),
            ast::Step::Destroy(ast::ObjectAction::Long {
                result: Some(name), ..
            }) => Some((
                name,
                ObjectReceipt::Movement {
                    receipt: MovementReceipt::Destroy {
                        receipt: ReceiptReference::new(receipt),
                    },
                },
            )),
            ast::Step::Banish(
                ast::BanishAction::Observed {
                    result: Some(name), ..
                }
                | ast::BanishAction::Top {
                    result: Some(name), ..
                },
            ) => Some((
                name,
                ObjectReceipt::Movement {
                    receipt: MovementReceipt::Banish {
                        receipt: ReceiptReference::new(receipt),
                    },
                },
            )),
            ast::Step::Banish(ast::BanishAction::Objects(objects))
                if let ast::ObjectAction::Long {
                    result: Some(name), ..
                } = objects.as_ref() =>
            {
                Some((
                    name,
                    ObjectReceipt::Movement {
                        receipt: MovementReceipt::Banish {
                            receipt: ReceiptReference::new(receipt),
                        },
                    },
                ))
            }
            ast::Step::Look(value) => Some((
                &value.bind,
                ObjectReceipt::Look {
                    receipt: ReceiptReference::new(receipt),
                },
            )),
            ast::Step::Move(value) => value.result.as_ref().map(|name| {
                (
                    name,
                    ObjectReceipt::Movement {
                        receipt: match value.to {
                            // A whole-zone return is one unordered move, not a placed order;
                            // a chosen hand card placed at a fixed deck edge is one move too.
                            ast::Destination::Deck
                                if !matches!(value.r#ref, Some(ast::MoveObjects::Whole(_)))
                                    && !self.selected_hand_move(value) =>
                            {
                                MovementReceipt::Order {
                                    receipt: ReceiptReference::new(receipt),
                                }
                            }
                            ast::Destination::Deck
                            | ast::Destination::Field
                            | ast::Destination::Ex
                            | ast::Destination::Hand
                            | ast::Destination::Cemetery => MovementReceipt::Move {
                                receipt: ReceiptReference::new(receipt),
                            },
                        },
                    },
                )
            }),
            ast::Step::Search(value) => {
                if value.result.as_ref().is_some_and(|name| {
                    self.local.observations.contains_key(name)
                        || self.local.targets.contains_key(name)
                }) {
                    return Err(unsupported(path));
                }
                return self.search_result(step, receipt, path);
            }
            // A whole revealed hand stays a public observation for later steps of the effect.
            ast::Step::Reveal(value)
                if matches!(value.r#ref, Some(ast::RevealRef::WholeHand(_))) =>
            {
                Some((
                    &value.bind,
                    ObjectReceipt::Reveal {
                        receipt: ReceiptReference::new(receipt),
                    },
                ))
            }
            _ => None,
        };
        if let Some((name, saved_receipt)) = saved
            && (self.local.targets.contains_key(name)
                || self.receipt_reads.evolutions.contains_key(name)
                || self.local.searches.contains(name)
                || self
                    .local
                    .observations
                    .insert(name.clone(), saved_receipt)
                    .is_some())
        {
            return Err(unsupported(path));
        }
        Ok(())
    }

    pub(super) fn followed(&self, follow: &str, path: &str) -> Result<Selector, LoweringError> {
        self.local
            .ex_outputs
            .get(follow)
            .cloned()
            .or_else(|| {
                self.local
                    .field_outputs
                    .get(follow)
                    .map(|receipt| Selector::MoveAfter {
                        receipt: receipt.receipt.clone(),
                        permission: super::super::FollowPermission::SameEffectExplicitReference {},
                    })
            })
            .ok_or_else(|| unsupported(path))
    }

    fn observed(
        &self,
        value: &ast::Observed,
        usage: ObservationUse,
        path: &str,
    ) -> Result<Selector, LoweringError> {
        let (name, before) = match &value.r#in {
            ast::Observation::Binding(name) => (name, false),
            ast::Observation::Before {
                objects_of,
                view: ast::Before::Before,
            } => (objects_of, true),
        };
        let receipt = self
            .local
            .observations
            .get(name)
            .ok_or_else(|| unsupported(path))?;
        if matches!(receipt, ObjectReceipt::Movement { receipt: MovementReceipt::Move { receipt } }
            if matches!(receipt.location(), super::super::ReceiptLocation::Local { id } if self.receipt_reads.whole_returns.contains(id)))
        {
            return Err(unsupported(path));
        }
        if let ObjectReceipt::RevealUntil { members, .. } = receipt {
            use super::super::RevealUntilMembers;
            if !matches!(
                (members, usage),
                (RevealUntilMembers::Matched, ObservationUse::Move)
                    | (RevealUntilMembers::Revealed, ObservationUse::Shuffle)
            ) || before
            {
                return Err(unsupported(path));
            }
        }
        let look = matches!(
            receipt,
            ObjectReceipt::Look { .. } | ObjectReceipt::RevealUntil { .. }
        );
        if matches!(
            receipt,
            ObjectReceipt::Movement {
                receipt: MovementReceipt::Order { .. } | MovementReceipt::Banish { .. }
            }
        ) && !matches!(
            usage,
            ObservationUse::OrderRemainder | ObservationUse::Remainder
        ) {
            return Err(unsupported(path));
        }
        if !look
            && (!before
                || matches!(usage, ObservationUse::Move)
                || matches!(usage, ObservationUse::Remainder)
                    && !matches!(
                        receipt,
                        ObjectReceipt::Movement {
                            receipt: MovementReceipt::Move { .. } | MovementReceipt::Order { .. }
                        }
                    ))
        {
            return Err(unsupported(path));
        }
        let input = Selector::ReceiptMembers {
            receipt: receipt.clone(),
            projection: MemberProjection::Before,
        };
        if let Some(except) = &value.except {
            Ok(Selector::Difference {
                input: Box::new(input),
                except: Box::new(self.observed_except(
                    except,
                    if matches!(
                        usage,
                        ObservationUse::Order
                            | ObservationUse::OrderRemainder
                            | ObservationUse::Shuffle
                    ) {
                        ObservationUse::OrderRemainder
                    } else {
                        ObservationUse::Remainder
                    },
                    path,
                )?),
            })
        } else {
            Ok(input)
        }
    }

    fn observed_except(
        &self,
        value: &ast::ObservedExcept,
        usage: ObservationUse,
        path: &str,
    ) -> Result<Selector, LoweringError> {
        match value {
            ast::ObservedExcept::Atom(atom) => self.observed(atom, usage, path),
            ast::ObservedExcept::Union { any_of } => {
                if any_of.is_empty() {
                    return Err(unsupported(path));
                }
                Ok(Selector::Union {
                    sets: any_of
                        .iter()
                        .map(|atom| self.observed(atom, usage, path))
                        .collect::<Result<Vec<_>, _>>()?,
                })
            }
        }
    }

    pub(super) fn shuffled_bottom_cards(
        &self,
        observed: &ast::Observed,
        path: &str,
    ) -> Result<Selector, LoweringError> {
        self.observed(observed, ObservationUse::Shuffle, path)
    }

    fn self_return(&self, objects: &ast::Objects, path: &str) -> Result<Action, LoweringError> {
        if !matches!(objects, ast::Objects::This(_))
            || (self.leave_event.is_some() && !self.departure_to_cemetery)
        {
            return Err(unsupported(path));
        }
        let object = match self.leave_event {
            Some(event) => ObjectOperand::FollowEventMove {
                event: MovementEvent::LeaveField { event },
            },
            None if self.discard_event.is_some() => ObjectOperand::FollowEventMove {
                event: MovementEvent::Discard {
                    event: self.discard_event.ok_or_else(|| unsupported(path))?,
                },
            },
            None if self.source_can_enter_field => ObjectOperand::SourceHolder {},
            None => return Err(unsupported(path)),
        };
        Ok(Action::Move {
            objects: Selector::Objects {
                objects: vec![object],
            },
            movement: MoveSpec {
                to: MoveDestination::Shared {
                    zone: super::super::ZoneRef {
                        player: if self.leave_event.is_some() {
                            PlayerRef::Owner {}
                        } else {
                            PlayerRef::Controller {}
                        },
                        kind: ZoneKind::Field,
                    },
                },
                initial_posture: None,
                entry_effects: vec![],
                position: None,
                order: None,
            },
            reason: MoveReason::Put,
        })
    }

    /// 「それを場に出す」 follows the observed card into the cemetery generation its departure
    /// created; a card that has since moved on is not fetched (CR 10.7, LKI).
    fn departed_return(&self, value: &ast::Move, path: &str) -> Result<Action, LoweringError> {
        let event = self.departed_subject.ok_or_else(|| unsupported(path))?;
        if value.top.is_some()
            || value.position.is_some()
            || value.order.is_some()
            || value.result.is_some()
        {
            return Err(unsupported(path));
        }
        Ok(Action::Move {
            objects: Selector::Objects {
                objects: vec![ObjectOperand::FollowEventMove {
                    event: MovementEvent::LeaveField { event },
                }],
            },
            movement: MoveSpec {
                to: MoveDestination::Shared {
                    zone: super::super::ZoneRef {
                        player: PlayerRef::Owner {},
                        kind: ZoneKind::Field,
                    },
                },
                initial_posture: None,
                entry_effects: vec![],
                position: None,
                order: None,
            },
            reason: MoveReason::Put,
        })
    }

    /// Entry must preserve the generation authorized by a choice or successful movement.
    fn field_entry_move(&mut self, value: &ast::Move, path: &str) -> Result<Action, LoweringError> {
        if let Some(ast::MoveObjects::Field(ast::Objects::Follow { follow })) = &value.r#ref {
            if value.top.is_some() || value.position.is_some() || value.order.is_some() {
                return Err(unsupported(path));
            }
            return Ok(shared_put(self.followed(follow, path)?, ZoneKind::Field));
        }
        if let Some(ast::MoveObjects::Observed(observed)) = &value.r#ref {
            if value.top.is_some()
                || value.position.is_some()
                || value.order.is_some()
                || value.acted.is_some()
                || value.result.as_ref().is_none_or(String::is_empty)
            {
                return Err(unsupported(path));
            }
            let objects = self.observed(observed, ObservationUse::Move, path)?;
            if !super::super::reveal_until::matched(&objects) {
                return Err(unsupported(path));
            }
            return Ok(shared_put(objects, ZoneKind::Field));
        }
        let Some(ast::MoveObjects::Field(objects @ ast::Objects::Bound(name))) = &value.r#ref
        else {
            return Err(unsupported(path));
        };
        if !self.local.targets.contains_key(name)
            || (self.field_entry.multi.contains(name)
                && self.field_entry.adjacent.as_deref() != Some(name.as_str()))
            || value.top.is_some()
            || value.position.is_some()
            || value.order.is_some()
            || value.result.is_none()
        {
            return Err(unsupported(path));
        }
        let mut action = shared_put(self.objects(objects, path)?, ZoneKind::Field);
        if let (
            Some(holder),
            Action::Move {
                movement:
                    MoveSpec {
                        to: MoveDestination::Shared { zone },
                        ..
                    },
                ..
            },
        ) = (
            self.local
                .targets
                .get(name)
                .and_then(|binding| self.field_entry.holders.get(&binding.key())),
            &mut action,
        ) {
            zone.player.clone_from(holder);
        }
        Ok(action)
    }

    pub(super) fn banish(
        &mut self,
        value: &ast::BanishAction,
        path: &str,
    ) -> Result<Action, LoweringError> {
        Ok(Action::Banish {
            objects: match value {
                ast::BanishAction::Top { top, .. } => self.banish_deck_slice(top, path)?,
                ast::BanishAction::Observed { r#ref, .. } => {
                    self.observed(r#ref, ObservationUse::Move, path)?
                }
                ast::BanishAction::Union { r#ref: union } => {
                    self.public_banish_union(union, path)?
                }
                ast::BanishAction::Objects(objects)
                    if let ast::ObjectAction::Short(ast::Objects::Follow { follow }) =
                        objects.as_ref()
                        && self.local.field_outputs.get(follow).is_some_and(|output| {
                            output.kind == FieldOutputKind::ReturnedSource
                        }) =>
                {
                    self.followed(follow, path)?
                }
                ast::BanishAction::Objects(objects)
                    if let ast::ObjectAction::Long {
                        r#ref: ast::Objects::Bound(name),
                        result: Some(_),
                    } = objects.as_ref()
                        && (self.local.observed_targets.contains(name)
                            || self.local.cemetery_banish_targets.contains(name)) =>
                {
                    self.objects(&ast::Objects::Bound(name.clone()), path)?
                }
                ast::BanishAction::Objects(objects)
                    if let Some(event) = self.leave_event
                        && matches!(
                            **objects,
                            ast::ObjectAction::Short(ast::Objects::This(_))
                                | ast::ObjectAction::Long {
                                    r#ref: ast::Objects::This(_),
                                    result: None,
                                }
                        ) =>
                {
                    // A Lastword's "this" has already moved; banish the generation it became.
                    if !self.departure_to_cemetery {
                        return Err(unsupported(path));
                    }
                    Selector::Objects {
                        objects: vec![ObjectOperand::FollowEventMove {
                            event: MovementEvent::LeaveField { event },
                        }],
                    }
                }
                ast::BanishAction::Objects(objects)
                    if let ast::ObjectAction::Short(ast::Objects::Zone(query))
                    | ast::ObjectAction::Long {
                        r#ref: ast::Objects::Zone(query),
                        result: None,
                    } = objects.as_ref()
                        && matches!(query.zone, ast::Zone::Ex) =>
                {
                    self.zone_objects(query, ZoneKind::Ex, path)?
                }
                ast::BanishAction::Objects(objects) => self.action_objects(objects, path)?,
            },
        })
    }

    fn public_banish_union(
        &mut self,
        union: &ast::PublicBanishUnion,
        path: &str,
    ) -> Result<Selector, LoweringError> {
        let [first, second] = union.any_of.as_slice() else {
            return Err(unsupported(path));
        };
        if !matches!((&first.who, &second.who), (ast::Side::All, ast::Side::All))
            || !matches!(
                (&first.zone, &second.zone),
                (ast::Zone::Field, ast::Zone::Ex) | (ast::Zone::Ex, ast::Zone::Field)
            )
        {
            return Err(unsupported(path));
        }
        Ok(Selector::Union {
            sets: [ZoneKind::Field, ZoneKind::Ex]
                .into_iter()
                .map(|zone| {
                    Ok(Selector::Zone {
                        players: PlayerSet {
                            relation: PlayerRelation::All,
                            relative_to: PlayerRef::Controller {},
                            cardinality: Cardinality {
                                minimum: Nat(0),
                                maximum: None,
                            },
                            text_quantifier: TextQuantifier::All,
                        },
                        zone,
                        view: super::super::SelectionView::Current {},
                        binding: super::super::Binding::new(self.allocator.id(path)?, self.scope),
                        predicate: Box::new(super::Expr::Literal(super::super::Bool(true))),
                    })
                })
                .collect::<Result<Vec<_>, LoweringError>>()?,
        })
    }

    /// A move to the field carries its arrival posture and entry effects on the movement itself.
    fn field_move(&mut self, value: &ast::Move, path: &str) -> Result<Action, LoweringError> {
        let mut action = match &value.r#ref {
            Some(ast::MoveObjects::Field(objects @ ast::Objects::This(_))) => {
                self.self_return(objects, path)?
            }
            Some(ast::MoveObjects::Field(ast::Objects::Bound(name)))
                if name == "it" && self.departed_subject.is_some() =>
            {
                self.departed_return(value, path)?
            }
            _ => self.field_entry_move(value, path)?,
        };
        let Action::Move { movement, .. } = &mut action else {
            if value.entry_effects.is_some() {
                return Err(unsupported(path));
            }
            return Ok(action);
        };
        movement.initial_posture = value.acted.as_ref().map(|_| Posture::Acted);
        movement.entry_effects = entry_effects(value.entry_effects.as_deref(), path)?;
        Ok(action)
    }

    fn field_objects_move(
        &mut self,
        value: &ast::Move,
        source_objects: Option<&ast::Objects>,
        public_query: Option<&ast::PublicQuery>,
        path: &str,
    ) -> Result<Action, LoweringError> {
        if matches!(source_objects, Some(ast::Objects::Bound(name)) if self.local.hand_targets.contains(name))
            && matches!(
                value.to,
                ast::Destination::Hand | ast::Destination::Cemetery
            )
        {
            return Err(unsupported(path));
        }
        if matches!(value.to, ast::Destination::Deck) {
            return if let Some(objects) = source_objects {
                self.selected_deck_move(value, objects, path)
            } else {
                let query = public_query.ok_or_else(|| unsupported(path))?;
                let objects = self.public_move_objects(query, path)?;
                Self::fixed_deck_move(value, objects, false, path)
            };
        }
        if value.position.is_some()
            || value.order.is_some()
            || !self.supports_move_result(value, source_objects, public_query)
        {
            return Err(unsupported(path));
        }
        let zone = match value.to {
            ast::Destination::Hand => OwnerZone::Hand,
            ast::Destination::Cemetery => OwnerZone::Cemetery,
            ast::Destination::Ex => OwnerZone::Ex,
            ast::Destination::Deck | ast::Destination::Field => {
                return Err(unsupported(path));
            }
        };
        if matches!(source_objects, Some(ast::Objects::This(_)))
            && zone == OwnerZone::Ex
            && self.activation_zone == Some(ZoneKind::Hand)
        {
            // 「自分の手札のこれをEXエリアに置く」 as the effect names only the private source.
            return Ok(owner_put(
                super::hand_payment::source(self.card_allocator, path)?,
                OwnerZone::Ex,
            ));
        }
        let objects = self.ordinary_move_source(source_objects, public_query, zone, path)?;
        if zone == OwnerZone::Ex
            && matches!(&value.r#ref, Some(ast::MoveObjects::Field(ast::Objects::Bound(name))) if self.local.opponent_cemetery_targets.contains(name))
        {
            return Ok(shared_put(objects, ZoneKind::Ex));
        }
        Ok(owner_put(objects, zone))
    }

    pub(super) fn observed_move(
        &mut self,
        value: &ast::Move,
        path: &str,
    ) -> Result<Action, LoweringError> {
        if (value.acted.is_some() || value.entry_effects.is_some())
            && !matches!(value.to, ast::Destination::Field)
        {
            return Err(unsupported(path));
        }
        if let Some(action) = self.public_reveal_move(value, path)? {
            return Ok(action);
        }
        if let Some(action) = self.hand_departure_self_move(value, path)? {
            return Ok(action);
        }
        if let Some(ast::MoveObjects::PublicUnion { any_of }) = &value.r#ref {
            return self.public_field_ex_return(value, any_of, path);
        }
        if matches!(value.to, ast::Destination::Field) {
            return self.field_move(value, path);
        }
        if let Some(top) = &value.top {
            return self.top_move(value, top, path);
        }
        let public_query = match &value.r#ref {
            Some(ast::MoveObjects::Public(query)) => Some(query.as_ref()),
            _ => None,
        };
        let source_objects = match &value.r#ref {
            Some(ast::MoveObjects::Field(objects)) => Some(objects),
            _ => None,
        };
        if source_objects.is_some() || public_query.is_some() {
            return self.field_objects_move(value, source_objects, public_query, path);
        }
        let Some(ast::MoveObjects::Observed(observed)) = &value.r#ref else {
            return Err(unsupported(path));
        };
        let cards = self.observed(
            observed,
            if matches!(value.to, ast::Destination::Deck) {
                ObservationUse::Order
            } else {
                ObservationUse::Move
            },
            path,
        )?;
        self.observed_destination(value, cards, path)
    }

    fn public_field_ex_return(
        &mut self,
        value: &ast::Move,
        queries: &[ast::PublicQuery; 2],
        path: &str,
    ) -> Result<Action, LoweringError> {
        let [first, second] = queries;
        if !matches!(value.to, ast::Destination::Hand)
            || first.who != second.who
            || !matches!(
                (&first.zone, &second.zone),
                (ast::PublicZone::Field, ast::PublicZone::Ex)
                    | (ast::PublicZone::Ex, ast::PublicZone::Field)
            )
            || value.top.is_some()
            || value.position.is_some()
            || value.order.is_some()
            || value.result.is_some()
        {
            return Err(unsupported(path));
        }
        let sets = vec![
            self.public_move_objects(first, &format!("{path}/ref/any_of/0"))?,
            self.public_move_objects(second, &format!("{path}/ref/any_of/1"))?,
        ];
        Ok(owner_put(Selector::Union { sets }, OwnerZone::Hand))
    }

    fn observed_destination(
        &mut self,
        value: &ast::Move,
        cards: Selector,
        path: &str,
    ) -> Result<Action, LoweringError> {
        match value.to {
            ast::Destination::Ex if value.position.is_none() && value.order.is_none() => {
                Ok(shared_put(cards, ZoneKind::Ex))
            }
            ast::Destination::Cemetery if value.position.is_none() && value.order.is_none() => {
                Ok(owner_put(cards, OwnerZone::Cemetery))
            }
            ast::Destination::Hand if value.position.is_none() && value.order.is_none() => {
                Ok(owner_put(cards, OwnerZone::Hand))
            }
            ast::Destination::Deck if value.order.is_some() => {
                self.observed_order(cards, value.position.as_ref(), path)
            }
            ast::Destination::Field
            | ast::Destination::Deck
            | ast::Destination::Ex
            | ast::Destination::Hand
            | ast::Destination::Cemetery => Err(unsupported(path)),
        }
    }
    fn hand_departure_self_move(
        &self,
        value: &ast::Move,
        path: &str,
    ) -> Result<Option<Action>, LoweringError> {
        let Some(ast::MoveObjects::Field(objects @ ast::Objects::This(_))) = &value.r#ref else {
            return Ok(None);
        };
        if self.discard_event.is_none() && self.banish_event.is_none() {
            return Ok(None);
        }
        let event = if let Some(event) = self.banish_event {
            MovementEvent::Banish { event }
        } else {
            MovementEvent::Discard {
                event: self.discard_event.ok_or_else(|| unsupported(path))?,
            }
        };
        if value.position.is_some()
            || value.order.is_some()
            || value.result.is_some()
            || value.top.is_some()
            || value.acted.is_some()
        {
            return Err(unsupported(path));
        }
        match value.to {
            ast::Destination::Field if self.banish_event.is_none() => {
                self.self_return(objects, path).map(Some)
            }
            ast::Destination::Ex => Ok(Some(owner_put(
                Selector::Objects {
                    objects: vec![ObjectOperand::FollowEventMove { event }],
                },
                OwnerZone::Ex,
            ))),
            ast::Destination::Field
            | ast::Destination::Deck
            | ast::Destination::Hand
            | ast::Destination::Cemetery => Err(unsupported(path)),
        }
    }
    fn selected_deck_move(
        &mut self,
        value: &ast::Move,
        objects: &ast::Objects,
        path: &str,
    ) -> Result<Action, LoweringError> {
        if matches!(objects, ast::Objects::Bound(name) if self.local.observed_targets.contains(name))
        {
            // The Order receipt lets a later remainder subtract the reordered cards.
            if value.order.is_none() {
                return Err(unsupported(path));
            }
            let cards = self.objects(objects, path)?;
            return self.observed_order(cards, value.position.as_ref(), path);
        }
        let objects = if let (ast::Objects::This(_), Some(event)) = (objects, self.leave_event) {
            if !self.departure_to_cemetery {
                return Err(unsupported(path));
            }
            Selector::Objects {
                objects: vec![ObjectOperand::FollowEventMove {
                    event: MovementEvent::LeaveField { event },
                }],
            }
        } else if let ast::Objects::Follow { follow } = objects {
            match self.local.observations.get(follow) {
                Some(ObjectReceipt::Movement {
                    receipt: receipt @ MovementReceipt::Discard { .. },
                }) => Selector::MoveAfter {
                    receipt: receipt.clone(),
                    permission: super::super::FollowPermission::SameEffectExplicitReference {},
                },
                _ => self.objects(objects, path)?,
            }
        } else {
            self.objects(objects, path)?
        };
        Self::fixed_deck_move(value, objects, self.selected_hand_move(value), path)
    }

    /// "Put cards from your hand on the bottom of your deck. Draw that many" counts a privately
    /// chosen hand card's move.
    fn selected_hand_move(&self, value: &ast::Move) -> bool {
        value.order.is_none()
            && matches!(&value.r#ref, Some(ast::MoveObjects::Field(ast::Objects::Bound(name)))
                if self.local.hand_targets.contains(name))
    }

    fn ordinary_move_source(
        &mut self,
        source_objects: Option<&ast::Objects>,
        public_query: Option<&ast::PublicQuery>,
        zone: OwnerZone,
        path: &str,
    ) -> Result<Selector, LoweringError> {
        if matches!(source_objects, Some(ast::Objects::This(_)))
            && zone == OwnerZone::Ex
            && self.leave_event.is_some()
            && !self.departure_to_cemetery
        {
            return Err(unsupported(path));
        }
        match (source_objects, self.leave_event, zone) {
            (Some(ast::Objects::This(_)), Some(event), OwnerZone::Ex) => Ok(Selector::Objects {
                objects: vec![ObjectOperand::FollowEventMove {
                    event: MovementEvent::LeaveField { event },
                }],
            }),
            (Some(ast::Objects::Zone(query)), _, OwnerZone::Cemetery)
                if matches!(query.zone, ast::Zone::Ex) =>
            {
                self.zone_objects(query, ZoneKind::Ex, path)
            }
            (Some(objects), _, _) => self.objects(objects, path),
            (None, _, _) => {
                self.public_move_objects(public_query.ok_or_else(|| unsupported(path))?, path)
            }
        }
    }

    fn public_move_objects(
        &mut self,
        query: &ast::PublicQuery,
        path: &str,
    ) -> Result<Selector, LoweringError> {
        let binding = super::Binding::new(
            self.card_allocator.id(path)?,
            self.card_allocator.scope(path)?,
        );
        super::costs::named_public_query(query, binding, path)
    }

    fn fixed_deck_move(
        value: &ast::Move,
        objects: Selector,
        counted: bool,
        path: &str,
    ) -> Result<Action, LoweringError> {
        if value.order.is_some() || (value.result.is_some() && !counted) {
            return Err(unsupported(path));
        }
        Ok(Action::Move {
            objects,
            movement: MoveSpec {
                to: MoveDestination::Owners {
                    zone: OwnerZone::Deck,
                },
                initial_posture: None,
                entry_effects: vec![],
                position: Some(deck_position(value.position.as_ref(), path)?),
                order: None,
            },
            reason: MoveReason::Put,
        })
    }

    fn observed_order(
        &mut self,
        cards: Selector,
        placement: Option<&ast::Placement>,
        path: &str,
    ) -> Result<Action, LoweringError> {
        let position = deck_position(placement, path)?;
        if matches!(position, Position::Index { .. }) {
            return Err(unsupported(path));
        }
        Ok(Action::Order {
            decision: DecisionId(self.card_allocator.id(path)?),
            cards: cards.clone(),
            destinations: vec![Placement {
                cards,
                zone: MoveDestination::Owners {
                    zone: OwnerZone::Deck,
                },
                position,
            }],
            chooser: PlayerRef::Controller {},
            visibility: Visibility::Only {
                players: PlayerSet {
                    relation: PlayerRelation::SelfPlayer,
                    relative_to: PlayerRef::Controller {},
                    cardinality: Cardinality {
                        minimum: Nat(1),
                        maximum: Some(Nat(1)),
                    },
                    text_quantifier: TextQuantifier::Implicit,
                },
            },
        })
    }

    pub(super) fn reveal(
        &mut self,
        value: &ast::Reveal,
        path: &str,
    ) -> Result<Action, LoweringError> {
        if value.top.is_some() || value.random.is_some() {
            return Err(unsupported(path));
        }
        match value.r#ref.as_ref().ok_or_else(|| unsupported(path))? {
            ast::RevealRef::Bound(name) => Ok(Action::Reveal {
                objects: Selector::Bound {
                    reference: self.local.target(name, path)?,
                },
            }),
            ast::RevealRef::WholeHand(hand) => {
                let ast::HandZone::Hand = hand.zone;
                if matches!(hand.who, ast::Side::All) {
                    return Err(unsupported(path));
                }
                let (relation, relative_to) = self.side_set(&hand.who, path)?;
                Ok(Action::Reveal {
                    objects: Selector::Zone {
                        players: PlayerSet {
                            relation,
                            relative_to,
                            cardinality: Cardinality {
                                minimum: Nat(1),
                                maximum: Some(Nat(1)),
                            },
                            text_quantifier: TextQuantifier::Implicit,
                        },
                        zone: ZoneKind::Hand,
                        view: super::SelectionView::Current {},
                        binding: super::Binding::new(self.allocator.id(path)?, self.scope),
                        predicate: Box::new(super::Expr::Literal(super::super::Bool(true))),
                    },
                })
            }
        }
    }

    /// Another player's top cards may only go to their owner's cemetery; EX stays own-deck only.
    fn top_move(
        &mut self,
        value: &ast::Move,
        top: &ast::DeckTop,
        path: &str,
    ) -> Result<Action, LoweringError> {
        let zone = match value.to {
            ast::Destination::Cemetery => OwnerZone::Cemetery,
            ast::Destination::Ex
                if own_deck(top)
                    || (top.n == 1
                        && matches!(&top.who, ast::DeckHolder::Bound(name)
                            if self.players.get(name).copied() == self.procedure_player)) =>
            {
                OwnerZone::Ex
            }
            ast::Destination::Ex
            | ast::Destination::Field
            | ast::Destination::Deck
            | ast::Destination::Hand => {
                return Err(unsupported(path));
            }
        };
        // A top-to-cemetery result is read only by receipt member conditions.
        if value.r#ref.is_some() || value.position.is_some() || value.order.is_some() {
            return Err(unsupported(path));
        }
        Ok(Action::Move {
            objects: self.deck_slice(top, path)?,
            movement: MoveSpec {
                to: MoveDestination::Owners { zone },
                initial_posture: None,
                entry_effects: vec![],
                position: None,
                order: None,
            },
            reason: MoveReason::Put,
        })
    }

    fn deck_slice(&mut self, top: &ast::DeckTop, path: &str) -> Result<Selector, LoweringError> {
        if top.n == 0 {
            return Err(unsupported(path));
        }
        let player = self.deck_holder(&top.who, path)?;
        Ok(deck_top_selector(player, super::Expr::Literal(Nat(top.n))))
    }

    fn banish_deck_slice(
        &mut self,
        top: &ast::BanishDeckTop,
        path: &str,
    ) -> Result<Selector, LoweringError> {
        let own = matches!(top.who, ast::DeckHolder::Side(ast::LeaderSide::Controller));
        let opponent = matches!(top.who, ast::DeckHolder::Side(ast::LeaderSide::Opponent));
        if !own
            && !opponent
            && !matches!(&top.who, ast::DeckHolder::Bound(name) if self.players.contains_key(name))
        {
            return Err(unsupported(path));
        }
        let player = self.deck_holder(&top.who, path)?;
        let count = if let ast::Number::Literal(n) = top.n.as_ref() {
            if *n <= 0 {
                return Err(unsupported(path));
            }
            super::Expr::Literal(Nat(n.unsigned_abs()))
        } else {
            let value = self.number(&top.n, path, &mut super::BTreeSet::new())?;
            if !own || !super::super::public_numbers::check(&value) {
                return Err(unsupported(path));
            }
            super::Expr::Compute(Box::new(super::super::NatOperation::CheckedInt { value }))
        };
        Ok(deck_top_selector(player, count))
    }

    fn deck_holder(
        &mut self,
        who: &ast::DeckHolder,
        path: &str,
    ) -> Result<PlayerRef, LoweringError> {
        Ok(match who {
            ast::DeckHolder::Side(ast::LeaderSide::Controller) => PlayerRef::Controller {},
            ast::DeckHolder::Side(ast::LeaderSide::Opponent) => {
                super::super::events::timing::opponent()
            }
            // The set survives in the IR; resolution fails loudly unless it has exactly one seat.
            ast::DeckHolder::Group(ast::DeckGroup::Opponents) => PlayerRef::RequireOne {
                players: Box::new(PlayerSet {
                    relation: PlayerRelation::Opponents,
                    relative_to: PlayerRef::Controller {},
                    cardinality: Cardinality {
                        minimum: Nat(0),
                        maximum: None,
                    },
                    text_quantifier: TextQuantifier::All,
                }),
            },
            ast::DeckHolder::OwnerOf { owner_of } => {
                self.selected_player(owner_of, super::super::Role::Owner, path)?
            }
            ast::DeckHolder::Bound(name) => PlayerRef::Bound {
                binding: *self.players.get(name).ok_or_else(|| unsupported(path))?,
            },
        })
    }

    fn single_follower_burial(&self, value: &ast::Move) -> bool {
        matches!(value.to, ast::Destination::Cemetery)
            && matches!(&value.r#ref, Some(ast::MoveObjects::Field(ast::Objects::Bound(name)))
                if self.local.targets.get(name).is_some_and(|binding|
                    self.receipt_reads.field_follower_choices.contains(&binding.key())))
    }

    fn supports_move_result(
        &self,
        value: &ast::Move,
        objects: Option<&ast::Objects>,
        public: Option<&ast::PublicQuery>,
    ) -> bool {
        let own_field = matches!(objects, Some(ast::Objects::Zone(query))
            if matches!(query.who, ast::Side::Controller) && matches!(query.zone, ast::Zone::Field))
            || matches!(public, Some(query)
                if matches!(query.who, ast::Side::Controller) && matches!(query.zone, ast::PublicZone::Field));
        value.result.is_none()
            || matches!(value.to, ast::Destination::Ex)
            || (matches!(value.to, ast::Destination::Cemetery) && own_field)
            || self.single_follower_burial(value)
            || matches!(objects, Some(ast::Objects::Bound(name))
                if self.local.observed_targets.contains(name)
                    && matches!(value.to, ast::Destination::Hand | ast::Destination::Cemetery))
    }
}

const fn own_deck(top: &ast::DeckTop) -> bool {
    matches!(top.who, ast::DeckHolder::Side(ast::LeaderSide::Controller))
}

const fn deck_top_selector(player: PlayerRef, count: super::Expr<Nat>) -> Selector {
    Selector::Ordered {
        zone: super::super::ZoneRef {
            player,
            kind: ZoneKind::Deck,
        },
        start: Position::Top {},
        count,
        direction: super::super::SliceDirection::Forward,
    }
}

pub(super) const fn shared_put(objects: Selector, kind: ZoneKind) -> Action {
    Action::Move {
        objects,
        movement: MoveSpec {
            to: MoveDestination::Shared {
                zone: super::super::ZoneRef {
                    player: PlayerRef::Controller {},
                    kind,
                },
            },
            initial_posture: None,
            entry_effects: vec![],
            position: None,
            order: None,
        },
        reason: MoveReason::Put,
    }
}

pub(super) const fn owner_put(objects: Selector, zone: OwnerZone) -> Action {
    Action::Move {
        objects,
        movement: MoveSpec {
            to: MoveDestination::Owners { zone },
            initial_posture: None,
            entry_effects: vec![],
            position: None,
            order: None,
        },
        reason: MoveReason::Put,
    }
}

fn deck_position(position: Option<&ast::Placement>, path: &str) -> Result<Position, LoweringError> {
    match position {
        Some(ast::Placement::Edge(ast::DeckEdge::Top)) => Ok(Position::Top {}),
        Some(ast::Placement::Edge(ast::DeckEdge::Bottom)) => Ok(Position::Bottom {}),
        Some(ast::Placement::Nth { nth }) => NonZeroU64::new(*nth)
            .map(|index| Position::Index {
                index: PositiveNat(index),
            })
            .ok_or_else(|| unsupported(path)),
        None | Some(ast::Placement::Chosen { .. } | ast::Placement::OneOf { .. }) => {
            Err(unsupported(path))
        }
    }
}

pub(super) fn entry_effects(
    effects: Option<&[ast::EntryEffect]>,
    path: &str,
) -> Result<Vec<Effect>, LoweringError> {
    match effects {
        None => Ok(vec![]),
        Some([ast::EntryEffect::Cannot { .. }]) => {
            Ok(trigger_restrictions::entry_without_fanfare())
        }
        Some([ast::EntryEffect::NoTrigger { no_trigger }]) if no_trigger.kinds.len() == 1 => {
            Ok(trigger_restrictions::entry_no_fanfare())
        }
        Some(_) => Err(unsupported(path)),
    }
}
