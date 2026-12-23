use super::super::{
    BoolRead, CharacteristicView, Comparison, CostSpec, CounterKind, DiscardEvent, EventPattern,
    IntFrozen, IntRead, LifeChangeEvent, LimitBreakState, NatFrozen, NumberRead, ObjectOperand,
    ObjectView, PlayerResource, Precondition, PreconditionKind, PreconditionReason, SnapshotFields,
    Stat, TraitId, TraitsFrozen, TriggerCondition,
};
use super::{
    Arithmetic, BTreeSet, Binding, BodyContext, Bool, Cardinality, CounterReadView, Expr, Int,
    IntOperation, LoweringError, Nat, NatRead, PlayerRef, PlayerRelation, PlayerSet, Predicate,
    SelectionView, Selector, TextQuantifier, ZoneKind, ast, unsupported,
};
use crate::ir::events::ex_departure::ExDepartureFilter;
use core::slice::from_ref;

pub(super) fn discarded_history(
    history: &ast::HistoryQuery,
    event: Binding<DiscardEvent>,
    path: &str,
) -> Result<super::super::HistoryQuery, LoweringError> {
    if !matches!(history.event, ast::HistoryEvent::Discarded)
        || !matches!(history.who, Some(ast::LeaderSide::Controller))
        || !matches!(history.from, Some(ast::HistoryOrigin::Hand(_)))
        || history.to.is_some()
        || history.r#where.is_some()
        || history.exclude.is_some()
        || matches!(history.distinct, Some(ast::HistoryDistinct::Subjects))
    {
        return Err(unsupported(path));
    }
    let trait_id = match &history.sel {
        None => None,
        Some(ast::HistorySubject::Single(subject))
            if subject.other.is_none() && subject.not_same_name_as_this.is_none() =>
        {
            let filter = super::movement::movement_filter(
                Some(true),
                false,
                Some(subject),
                false,
                path,
                super::movement::FilterSupport::Basic,
            )?;
            let trait_id = filter
                .trait_id
                .as_ref()
                .filter(|id| !id.0.trim().is_empty())
                .ok_or_else(|| unsupported(path))?;
            let only_trait = super::super::events::subject::SubjectFilter {
                own: Some(true),
                trait_id: Some(trait_id.clone()),
                ..Default::default()
            };
            if filter != only_trait {
                return Err(unsupported(path));
            }
            Some(trait_id.clone())
        }
        Some(ast::HistorySubject::Single(_) | ast::HistorySubject::Union(_)) => {
            return Err(unsupported(path));
        }
    };
    Ok(super::super::history_turn::discarded_query(
        event,
        trait_id.as_ref(),
    ))
}

fn limit_break_history(
    history: &ast::HistoryQuery,
    path: &str,
) -> Result<super::super::HistoryQuery, LoweringError> {
    if !matches!(history.who, Some(ast::LeaderSide::Controller))
        || history.sel.is_some()
        || history.from.is_some()
        || history.to.is_some()
        || history.r#where.is_some()
        || history.exclude.is_some()
        || matches!(history.distinct, Some(ast::HistoryDistinct::Subjects))
    {
        return Err(unsupported(path));
    }
    Ok(super::super::history_turn::limit_break_query())
}

fn life_history(
    history: &ast::HistoryQuery,
    event: Binding<LifeChangeEvent>,
    path: &str,
) -> Result<super::super::HistoryQuery, LoweringError> {
    let Some(ast::HistoryWhere::Life(filter)) = &history.r#where else {
        return Err(unsupported(path));
    };
    let up = matches!(filter.direction, ast::LifeDirection::Up);
    if history.who.is_none() || (up && !matches!(history.who, Some(ast::LeaderSide::Controller))) {
        return Err(unsupported(path));
    }
    Ok(super::super::history_turn::life_query(
        event,
        super::super::events::life::LifeFilter {
            crosses_zero: false,
            own: history
                .who
                .as_ref()
                .map(|who| matches!(who, ast::LeaderSide::Controller)),
            up: Some(up),
            own_turn: None,
        },
    ))
}

fn history_player(own: bool) -> PlayerRef {
    if own {
        PlayerRef::Controller {}
    } else {
        super::super::events::timing::opponent()
    }
}

fn quick_activation_history(
    history: &ast::HistoryQuery,
    path: &str,
) -> Result<super::super::HistoryQuery, LoweringError> {
    if !matches!(history.who, Some(ast::LeaderSide::Controller))
        || !matches!(
            &history.r#where,
            Some(ast::HistoryWhere::AbilityPlayed {
                kind: ast::AbilityHistoryKind::QuickActivation,
            })
        )
        || history.sel.is_some()
        || history.from.is_some()
        || history.to.is_some()
        || matches!(history.distinct, Some(ast::HistoryDistinct::Subjects))
    {
        return Err(unsupported(path));
    }
    Ok(super::super::history_turn::quick_activation_query(
        history.exclude.is_some(),
    ))
}

pub(super) fn qualify_costs(
    costs: &mut CostSpec,
    predicate: Option<Expr<Bool>>,
    path: &str,
) -> Result<(), LoweringError> {
    let Some(predicate) = predicate else {
        return Ok(());
    };
    let CostSpec::Ordered { steps } = costs else {
        return Err(unsupported(path));
    };
    let first = steps.first_mut().ok_or_else(|| unsupported(path))?;
    first.instruction.precondition = Some(Precondition {
        kind: PreconditionKind::CardTextPrerequisite,
        protects: first.instruction.id,
        reason: PreconditionReason::CardText {},
        predicate,
    });
    Ok(())
}

pub(super) fn leader_life_condition(
    threshold: &ast::PlayerThreshold,
    path: &str,
) -> Result<Predicate, LoweringError> {
    let (comparison, amount) = match (threshold.eq, threshold.le, threshold.ge) {
        (Some(amount), None, None) => (Comparison::Equal, amount),
        (None, Some(amount), None) => (Comparison::LessEqual, amount),
        (None, None, Some(amount)) => (Comparison::GreaterEqual, amount),
        _ => return Err(unsupported(path)),
    };
    Ok(Predicate::CompareInt {
        left: Expr::Live(Box::new(IntRead::PlayerResource {
            player: match threshold.who {
                ast::LeaderSide::Controller => PlayerRef::Controller {},
                ast::LeaderSide::Opponent => super::super::events::timing::opponent(),
            },
            property: PlayerResource::Life,
        })),
        comparison,
        right: Expr::Literal(Int(
            i64::try_from(amount).map_err(|_private| unsupported(path))?
        )),
    })
}

/// Reads the class of the ability controller's leader, so a transferred card follows its new controller.
pub(super) fn leader_class(class: &str) -> Expr<Bool> {
    Expr::Live(Box::new(BoolRead::LeaderClass {
        player: PlayerRef::Controller {},
        class: super::super::ClassId(class.to_owned()),
    }))
}

impl BodyContext<'_> {
    pub(super) fn attack_target_objects(&mut self, path: &str) -> Result<Selector, LoweringError> {
        let Some(super::super::events::subject::SubjectFields::Attack(event)) = self.subject_event
        else {
            return Err(unsupported(path));
        };
        let candidate = Binding::new(self.allocator.id(path)?, self.scope);
        Ok(super::super::events::attack::target_selector(
            event, candidate,
        ))
    }

    pub(super) fn activation_qualification(
        &mut self,
        activated: Option<&ast::Activate>,
        path: &str,
    ) -> Result<Option<Expr<Bool>>, LoweringError> {
        activated
            .and_then(|head| head.usable_if.as_ref())
            .map(|condition| self.qualification(condition, path))
            .transpose()
    }

    pub(super) fn qualification(
        &mut self,
        condition: &ast::Condition,
        path: &str,
    ) -> Result<Expr<Bool>, LoweringError> {
        let predicate = self.condition(condition, path)?;
        // A use prerequisite cannot depend on a later resolution capture or choice.
        if !self.resolution_captures.is_empty() {
            return Err(unsupported(path));
        }
        Ok(predicate)
    }

    fn frozen_population(
        &mut self,
        threshold: u64,
        spells: bool,
        path: &str,
    ) -> Result<Expr<Bool>, LoweringError> {
        if spells {
            return self.spell_chain_condition(threshold, path);
        }
        let count = ast::Number::Count {
            count: ast::CountQuery {
                acted: None,
                face_up: None,
                class: None,
                not_class: None,
                other: false,
                who: ast::Side::Controller,
                zone: ast::CountZone::Cemetery,
                kind: spells.then_some(ast::CountKind::Spell),
                keyword: None,
                r#trait: None,
                traits_any: None,
                name: None,
                names: Vec::new(),
                name_contains: None,
                orig_cost_eq: None,
                orig_cost_ge: None,
                token: None,
                not_token: None,
            },
        };
        Ok(Expr::Compute(Box::new(Predicate::CompareInt {
            left: self.resolution_count(&count, path, &mut BTreeSet::new())?,
            comparison: Comparison::GreaterEqual,
            right: Expr::Literal(Int(
                i64::try_from(threshold).map_err(|_private| unsupported(path))?
            )),
        })))
    }

    pub(super) fn history_condition(
        &mut self,
        history: &ast::HistoryQuery,
        path: &str,
    ) -> Result<Expr<Bool>, LoweringError> {
        if matches!(history.event, ast::HistoryEvent::Banished) {
            let subject = match &history.sel {
                Some(ast::HistorySubject::Single(subject)) => subject,
                None | Some(ast::HistorySubject::Union(_)) => return Err(unsupported(path)),
            };
            let filter = super::movement::movement_filter(
                None,
                false,
                Some(subject),
                false,
                path,
                super::movement::FilterSupport::Basic,
            )?;
            let name = filter
                .name
                .clone()
                .filter(|name| !name.0.is_empty())
                .ok_or_else(|| unsupported(path))?;
            if !matches!(history.who, Some(ast::LeaderSide::Controller))
                || !matches!(history.from, Some(ast::HistoryOrigin::Ex(_)))
                || history.to.is_some()
                || history.r#where.is_some()
                || history.exclude.is_some()
                || history.at_least.is_some_and(|n| n != 1)
                || matches!(history.distinct, Some(ast::HistoryDistinct::Subjects))
                || filter
                    != (super::super::events::subject::SubjectFilter {
                        name: Some(name.clone()),
                        ..Default::default()
                    })
            {
                return Err(unsupported(path));
            }
            return Ok(Expr::Live(Box::new(BoolRead::HistoryExists {
                query: super::super::history_turn::public::banished_query(
                    Binding::new(self.allocator.id(path)?, self.scope),
                    name,
                ),
            })));
        }
        let threshold = history.at_least.unwrap_or(1);
        Ok(Expr::Compute(Box::new(Predicate::CompareInt {
            left: self.history_number(history, path)?,
            comparison: Comparison::GreaterEqual,
            right: Expr::Literal(Int(
                i64::try_from(threshold).map_err(|_private| unsupported(path))?
            )),
        })))
    }

    // Intersection checks the actual destination without losing the followed generation.
    fn objects_in_play_zone(
        &mut self,
        location: &ast::ObjectLocation,
        path: &str,
    ) -> Result<Predicate, LoweringError> {
        let objects = match &location.r#ref {
            ast::Objects::Follow { follow } => self.followed(follow, path)?,
            reference @ (ast::Objects::Role { .. }
            | ast::Objects::This(_)
            | ast::Objects::Bound(_)
            | ast::Objects::Zone(_)
            | ast::Objects::EventHolder { .. }) => self.objects(reference, path)?,
        };
        let zone = super::play_restrictions::source_zone(&location.zone)
            .ok_or_else(|| unsupported(path))?;
        Ok(Predicate::Exists {
            objects: Selector::Intersection {
                sets: vec![
                    objects,
                    Selector::Zone {
                        players: PlayerSet {
                            relation: PlayerRelation::SelfPlayer,
                            relative_to: PlayerRef::Controller {},
                            cardinality: Cardinality {
                                minimum: Nat(0),
                                maximum: None,
                            },
                            text_quantifier: TextQuantifier::Implicit,
                        },
                        zone,
                        view: SelectionView::Current {},
                        binding: Binding::new(self.allocator.id(path)?, self.scope),
                        predicate: Box::new(Expr::Literal(Bool(true))),
                    },
                ],
            },
        })
    }

    pub(super) fn limit_break_target(
        &self,
        reference: &str,
        path: &str,
    ) -> Result<ObjectOperand, LoweringError> {
        self.local
            .targets
            .get(reference)
            .copied()
            .map(|selection| ObjectOperand::Selected { selection })
            .ok_or_else(|| unsupported(path))
    }

    fn limit_break_read(
        &self,
        reference: &str,
        state: LimitBreakState,
        path: &str,
    ) -> Result<Expr<Bool>, LoweringError> {
        Ok(Expr::Live(Box::new(BoolRead::LimitBreak {
            object: if reference == "this" {
                ObjectOperand::SourceHolder {}
            } else {
                self.limit_break_target(reference, path)?
            },
            state,
        })))
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Each author condition has one lowering branch."
    )]
    pub(super) fn condition(
        &mut self,
        value: &ast::Condition,
        path: &str,
    ) -> Result<Expr<Bool>, LoweringError> {
        Ok(Expr::Compute(Box::new(match value {
            ast::Condition::MyTurn(true) => Predicate::PlayerEquals {
                left: Expr::Literal(PlayerRef::Controller {}),
                right: Expr::Literal(PlayerRef::Active {}),
            },
            ast::Condition::MyTurn(false) => return Err(unsupported(path)),
            ast::Condition::InZone(location) => self.objects_in_play_zone(location, path)?,
            ast::Condition::PhysicalSourceInZone(zone) => {
                let zone = match zone.as_str() {
                    "field" => super::super::PhysicalSourceZone::Field,
                    "ex" => super::super::PhysicalSourceZone::Ex,
                    _ => return Err(unsupported(path)),
                };
                return Ok(Expr::Live(Box::new(BoolRead::PhysicalSourceInZone {
                    zone,
                })));
            }
            ast::Condition::Is(condition) => {
                let ast::AttackTargetReference::AttackTarget = condition.reference;
                let ast::FollowerKind::Follower = condition.kind;
                Predicate::Exists {
                    objects: self.attack_target_objects(path)?,
                }
            }
            ast::Condition::History(history) => {
                return match history {
                    ast::HistoryCondition::Dice(dice) => self.dice_history(dice, path),
                    ast::HistoryCondition::StatChanged(_) => Err(unsupported(path)),
                    ast::HistoryCondition::Other(query) => self.history_condition(query, path),
                };
            }
            ast::Condition::EnteredFrom(condition) => return self.entered_from(condition, path),
            ast::Condition::EnteredBy(condition) => return self.entered_by(condition, path),
            ast::Condition::PlayedFrom(condition) => self.played_from(condition, path)?,
            ast::Condition::Combo(threshold) => return Self::combo(*threshold, path),
            ast::Condition::Spellchain(threshold) => {
                return self.frozen_population(*threshold, true, path);
            }
            ast::Condition::Necro(threshold) => {
                return self.frozen_population(*threshold, false, path);
            }
            ast::Condition::Exists(query) => return self.public_exists(query, path),
            ast::Condition::LimitBroken(reference) => {
                return self.limit_break_read(reference, LimitBreakState::Normal, path);
            }
            ast::Condition::FinalLimitBroken(reference) => {
                return self.limit_break_read(reference, LimitBreakState::Final, path);
            }
            ast::Condition::FinalLimitBreakPossible(reference) => {
                return self.limit_break_read(reference, LimitBreakState::FinalPossible, path);
            }
            ast::Condition::Standing(ast::This::This) => Predicate::PostureEquals {
                left: Expr::Live(Box::new(super::super::PostureRead::Posture {
                    object: ObjectView::Current {
                        object: Box::new(ObjectOperand::SourceHolder {}),
                    },
                })),
                right: Expr::Literal(super::super::Posture::Standing),
            },
            ast::Condition::Awakened(true) => Predicate::CompareInt {
                left: Expr::Live(Box::new(IntRead::PlayerResource {
                    player: PlayerRef::Controller {},
                    property: PlayerResource::PpMaximum,
                })),
                comparison: Comparison::GreaterEqual,
                right: Expr::Literal(Int(7)),
            },
            ast::Condition::LeaderLife(threshold) => leader_life_condition(threshold, path)?,

            ast::Condition::Crimson(true) => {
                return Ok(Expr::Live(Box::new(BoolRead::Crimson {
                    player: PlayerRef::Controller {},
                })));
            }
            ast::Condition::LeaderClass(class) => return Ok(leader_class(class)),
            ast::Condition::Awakened(false) | ast::Condition::Crimson(false) => {
                return Err(unsupported(path));
            }
            ast::Condition::All(items) | ast::Condition::Any(items) => {
                let predicates = items
                    .iter()
                    .map(|item| self.condition(item, path))
                    .collect::<Result<Vec<_>, _>>()?;
                if matches!(value, ast::Condition::All(_)) {
                    Predicate::And { predicates }
                } else {
                    Predicate::Or { predicates }
                }
            }
            ast::Condition::Not(item) => Predicate::Not {
                predicate: self.condition(item, path)?,
            },
            ast::Condition::Cmp(value) => return self.comparison_condition(value, path),
            ast::Condition::Did(ast::DidResult::Named(name)) => {
                return self.move_success(name, path);
            }
            ast::Condition::Did(ast::DidResult::EntryPayment { r#where, .. }) => {
                let event = self.entry_event.ok_or_else(|| unsupported(path))?;
                let from = match r#where.zone {
                    ast::TargetSingleZone::Field => ZoneKind::Field,
                    ast::TargetSingleZone::Hand => ZoneKind::Hand,
                    ast::TargetSingleZone::Ex => ZoneKind::Ex,
                    ast::TargetSingleZone::Cemetery => ZoneKind::Cemetery,
                    ast::TargetSingleZone::Banish => ZoneKind::Banish,
                    ast::TargetSingleZone::EvolveDeck => ZoneKind::Evolve,
                };
                return Ok(Expr::Frozen(Box::new(
                    super::super::BoolFrozen::EntryAdditionalMaterial {
                        event,
                        from,
                        name: super::super::CardName(r#where.name.clone()),
                    },
                )));
            }
            ast::Condition::Paid(paid) => return self.paid_condition(paid, path),
        })))
    }

    /// Mode counts read only public counts fixed when the modes are chosen.
    pub(super) fn public_mode_condition(
        &mut self,
        comparison: &ast::BodyComparison,
        path: &str,
    ) -> Result<Expr<Bool>, LoweringError> {
        let ast::Number::Count { count } = &comparison.left else {
            return Err(unsupported(path));
        };
        if matches!(
            count.zone,
            ast::CountZone::Field
                | ast::CountZone::Cemetery
                | ast::CountZone::Ex
                | ast::CountZone::Banish
        ) {
            if !matches!(comparison.right, ast::Number::Literal(_)) {
                return Err(unsupported(path));
            }
            return self.comparison_condition(comparison, path);
        }
        if !matches!(comparison.op, ast::Comparison::Ge)
            || !matches!(comparison.right, ast::Number::Literal(1..))
            || !matches!(count.who, ast::Side::Controller)
            || !matches!(count.zone, ast::CountZone::EvolveDeck)
            || count.face_up != Some(true)
            || count.name.as_ref().is_none_or(String::is_empty)
            || !count.names.is_empty()
            || count.kind.is_some()
            || count.class.is_some()
            || count.not_class.is_some()
            || count.keyword.is_some()
            || count.other
            || count.r#trait.is_some()
            || count.traits_any.is_some()
            || count.name_contains.is_some()
            || count.orig_cost_eq.is_some()
            || count.token.is_some()
            || count.not_token.is_some()
        {
            return Err(unsupported(path));
        }
        self.comparison_condition(comparison, path)
    }

    fn comparison_condition(
        &mut self,
        value: &ast::BodyComparison,
        path: &str,
    ) -> Result<Expr<Bool>, LoweringError> {
        if let (Some(left), Some(right)) = (
            self.declared_natural(&value.left),
            self.declared_natural(&value.right),
        ) {
            return Ok(Expr::Compute(Box::new(Predicate::CompareNat {
                left,
                comparison: match value.op {
                    ast::Comparison::Eq => Comparison::Equal,
                    ast::Comparison::Ne => Comparison::NotEqual,
                    ast::Comparison::Lt => Comparison::Less,
                    ast::Comparison::Le => Comparison::LessEqual,
                    ast::Comparison::Gt => Comparison::Greater,
                    ast::Comparison::Ge => Comparison::GreaterEqual,
                },
                right,
            })));
        }
        if let (ast::Number::ReceiptCount { count }, ast::Number::Literal(threshold)) =
            (&value.left, &value.right)
        {
            let exists = matches!(
                (value.op, *threshold),
                (ast::Comparison::Ge, 1) | (ast::Comparison::Gt | ast::Comparison::Ne, 0)
            );
            let absent = matches!(
                (value.op, *threshold),
                (ast::Comparison::Lt, 1) | (ast::Comparison::Le | ast::Comparison::Eq, 0)
            );
            if exists || absent {
                let predicate = self.receipt_any(count, path)?;
                return Ok(if exists {
                    predicate
                } else {
                    Expr::Compute(Box::new(Predicate::Not { predicate }))
                });
            }
        }
        let left = self.number(&value.left, path, &mut BTreeSet::new())?;
        let right = self.number(&value.right, path, &mut BTreeSet::new())?;
        let mut predicates = [
            self.stat_guard(&value.left, &left),
            self.stat_guard(&value.right, &right),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
        let comparison = Expr::Compute(Box::new(Predicate::CompareInt {
            left,
            comparison: match value.op {
                ast::Comparison::Eq => Comparison::Equal,
                ast::Comparison::Ne => Comparison::NotEqual,
                ast::Comparison::Lt => Comparison::Less,
                ast::Comparison::Le => Comparison::LessEqual,
                ast::Comparison::Gt => Comparison::Greater,
                ast::Comparison::Ge => Comparison::GreaterEqual,
            },
            right,
        }));
        if predicates.is_empty() {
            return Ok(comparison);
        }
        predicates.push(comparison);
        Ok(Expr::Compute(Box::new(Predicate::And { predicates })))
    }

    pub(super) fn entered_from(
        &self,
        condition: &ast::EntryOriginCondition,
        path: &str,
    ) -> Result<Expr<Bool>, LoweringError> {
        let zone = match condition.zone {
            ast::EntryOriginZone::Hand => ZoneKind::Hand,
            ast::EntryOriginZone::Deck => ZoneKind::Deck,
            ast::EntryOriginZone::Cemetery => ZoneKind::Cemetery,
        };
        let event = match condition.reference {
            ast::EntryOriginReference::This => self.entry_event,
            ast::EntryOriginReference::It => match self.subject_event {
                Some(super::super::events::subject::SubjectFields::Entry(event)) => Some(event),
                _ => return Err(unsupported(path)),
            },
        };
        if let Some(event) = event {
            return Ok(Expr::Compute(Box::new(Predicate::Equal {
                operands: Box::new(super::super::ValueEquality::EntryOrigin {
                    left: Expr::Frozen(Box::new(super::super::EntryOriginFields::EnterFieldFrom {
                        event,
                    })),
                    right: Expr::Literal(super::super::EntryOrigin::Zone { zone }),
                }),
            })));
        }
        if self.evolution.is_none()
            || zone != ZoneKind::Cemetery
            || !matches!(condition.reference, ast::EntryOriginReference::This)
        {
            return Err(unsupported(path));
        }
        Ok(Expr::Live(Box::new(BoolRead::FieldEntryOrigin {
            object: ObjectOperand::SourceHolder {},
            zone,
        })))
    }

    pub(super) fn entered_by(
        &self,
        condition: &ast::EntryCondition,
        path: &str,
    ) -> Result<Expr<Bool>, LoweringError> {
        let method = match condition.by {
            ast::EntryMethod::Ability => super::super::EntryMethod::AbilityPut,
            ast::EntryMethod::Play => super::super::EntryMethod::Play,
        };
        if let Some(source) = &condition.source {
            let event = self.entry_event.ok_or_else(|| unsupported(path))?;
            if method != super::super::EntryMethod::AbilityPut || source.r#trait.is_empty() {
                return Err(unsupported(path));
            }
            return Ok(Expr::Compute(Box::new(Predicate::HasTrait {
                traits: Expr::Frozen(Box::new(TraitsFrozen::EnterFieldAbilitySourceTraits {
                    event,
                })),
                trait_id: TraitId(source.r#trait.clone()),
            })));
        }
        if let Some(event) = self.entry_event {
            return Ok(Expr::Compute(Box::new(Predicate::Equal {
                operands: Box::new(super::super::ValueEquality::EntryMethod {
                    left: Expr::Frozen(Box::new(
                        super::super::EntryMethodFields::EnterFieldMethod { event },
                    )),
                    right: Expr::Literal(method),
                }),
            })));
        }
        if self.evolution.is_some() {
            return Ok(Expr::Live(Box::new(BoolRead::FieldEntryMethod {
                object: ObjectOperand::SourceHolder {},
                method,
            })));
        }
        Err(unsupported(path))
    }

    fn played_from(
        &self,
        condition: &ast::PlayedFromCondition,
        path: &str,
    ) -> Result<Predicate, LoweringError> {
        let zone = match condition.from {
            ast::PlayedZone::Hand => ZoneKind::Hand,
            ast::PlayedZone::Ex => ZoneKind::Ex,
        };
        if self.spell.is_some() {
            return Ok(Predicate::And {
                predicates: vec![Expr::Live(Box::new(BoolRead::CardPlayOrigin {
                    zone,
                    execution: super::super::ExecutionRef::Current {},
                }))],
            });
        }
        let event = self.entry_event.ok_or_else(|| unsupported(path))?;
        let method = Predicate::Equal {
            operands: Box::new(super::super::ValueEquality::EntryMethod {
                left: Expr::Frozen(Box::new(
                    super::super::EntryMethodFields::EnterFieldMethod { event },
                )),
                right: Expr::Literal(super::super::EntryMethod::Play),
            }),
        };
        let origin = Predicate::Equal {
            operands: Box::new(super::super::ValueEquality::EntryOrigin {
                left: Expr::Frozen(Box::new(super::super::EntryOriginFields::EnterFieldFrom {
                    event,
                })),
                right: Expr::Literal(super::super::EntryOrigin::Zone { zone }),
            }),
        };
        Ok(Predicate::And {
            predicates: vec![
                Expr::Compute(Box::new(method)),
                Expr::Compute(Box::new(origin)),
            ],
        })
    }

    fn move_success(&self, name: &str, path: &str) -> Result<Expr<Bool>, LoweringError> {
        if let Some(receipt) = self.receipt_reads.evolutions.get(name) {
            return Ok(Expr::Frozen(Box::new(
                super::super::BoolFrozen::EvolutionSucceeded {
                    receipt: super::super::ReceiptReference::new(*receipt),
                },
            )));
        }
        let receipt = self
            .local
            .observations
            .get(name)
            .ok_or_else(|| unsupported(path))?;
        if !matches!(
            receipt,
            super::super::ObjectReceipt::Movement {
                receipt: super::super::MovementReceipt::Move { .. }
            }
        ) {
            return Err(unsupported(path));
        }
        Ok(Expr::Compute(Box::new(Predicate::Exists {
            objects: Selector::ReceiptMembers {
                receipt: receipt.clone(),
                projection: super::super::MemberProjection::Before,
            },
        })))
    }

    fn combo(threshold: u64, path: &str) -> Result<Expr<Bool>, LoweringError> {
        if threshold == 0 {
            return Err(unsupported(path));
        }
        Ok(Expr::Compute(Box::new(Predicate::CompareInt {
            left: Expr::Compute(Box::new(IntOperation::FromNat {
                value: Expr::Live(Box::new(NatRead::Combo {
                    player: PlayerRef::Controller {},
                    execution: super::super::ExecutionRef::Current {},
                })),
            })),
            comparison: Comparison::GreaterEqual,
            right: Expr::Literal(Int(
                i64::try_from(threshold).map_err(|_private| unsupported(path))?
            )),
        })))
    }

    fn history_number(
        &mut self,
        history: &ast::HistoryQuery,
        path: &str,
    ) -> Result<Expr<Int>, LoweringError> {
        if matches!(history.event, ast::HistoryEvent::Banished) {
            return Err(unsupported(path));
        }
        let read = if matches!(
            &history.r#where,
            Some(ast::HistoryWhere::AttackSource { .. })
        ) {
            if !matches!(history.event, ast::HistoryEvent::Attacked)
                || history.who.is_some()
                || history.sel.is_some()
                || history.from.is_some()
                || history.to.is_some()
                || history.at_least.is_some()
                || history.exclude.is_some()
                || matches!(history.distinct, Some(ast::HistoryDistinct::Subjects))
            {
                return Err(unsupported(path));
            }
            NatRead::SourceAttacksThisTurn {}
        } else {
            NatRead::HistoryCount {
                query: self.history_query(history, path)?,
                count: match history.distinct {
                    Some(ast::HistoryDistinct::Subjects) => super::super::HistoryCount::Subjects,
                    None | Some(ast::HistoryDistinct::Facts) => super::super::HistoryCount::Facts,
                },
            }
        };
        Ok(Expr::Compute(Box::new(IntOperation::FromNat {
            value: Expr::Live(Box::new(read)),
        })))
    }

    fn played_history(
        &mut self,
        history: &ast::HistoryQuery,
        id: u64,
        path: &str,
    ) -> Result<super::super::HistoryQuery, LoweringError> {
        use super::super::history_turn::PlayedHistoryFilter;
        if history.from.is_some()
            || history.to.is_some()
            || matches!(history.distinct, Some(ast::HistoryDistinct::Subjects))
        {
            return Err(unsupported(path));
        }
        let own = history
            .who
            .as_ref()
            .map(|side| matches!(side, ast::LeaderSide::Controller));
        let player = own.map(history_player);
        let Some(subject) = &history.sel else {
            return Ok(super::super::history_turn::played_query(
                Binding::new(id, self.scope),
                player,
            ));
        };
        if own != Some(true) {
            return Err(unsupported(path));
        }
        let plan = match subject {
            ast::HistorySubject::Union(union) => {
                let [left, right] = &union.traits_any;
                if left.is_empty() || right.is_empty() || left == right {
                    return Err(unsupported(path));
                }
                PlayedHistoryFilter::TraitsAny([TraitId(left.clone()), TraitId(right.clone())])
            }
            ast::HistorySubject::Single(subject) => {
                let filter = super::movement::movement_filter(
                    Some(true),
                    false,
                    Some(subject),
                    false,
                    path,
                    super::movement::FilterSupport::Basic,
                )?;
                PlayedHistoryFilter::from_subject(&filter).ok_or_else(|| unsupported(path))?
            }
        };
        let card = Binding::new(self.allocator.id(path)?, self.scope);
        Ok(plan.query(Binding::new(id, self.scope), card))
    }

    pub(super) fn history_query(
        &mut self,
        history: &ast::HistoryQuery,
        path: &str,
    ) -> Result<super::super::HistoryQuery, LoweringError> {
        use super::super::history_turn::{SubjectHistoryKind, subject_query};
        if matches!(history.event, ast::HistoryEvent::LimitBreak) {
            return limit_break_history(history, path);
        }
        if matches!(history.event, ast::HistoryEvent::AbilityPlayed) {
            return quick_activation_history(history, path);
        }
        let id = self.allocator.id(path)?;
        if matches!(history.event, ast::HistoryEvent::Discarded) {
            return discarded_history(history, Binding::new(id, self.scope), path);
        }
        let own = history
            .who
            .as_ref()
            .map(|side| matches!(side, ast::LeaderSide::Controller));
        if matches!(
            history.event,
            ast::HistoryEvent::LifeChanged | ast::HistoryEvent::UbActivated
        ) && (history.sel.is_some()
            || history.from.is_some()
            || history.to.is_some()
            || matches!(history.distinct, Some(ast::HistoryDistinct::Subjects)))
        {
            return Err(unsupported(path));
        }
        let player = own.map(history_player);
        if history.exclude.is_some() && !matches!(history.event, ast::HistoryEvent::UbActivated) {
            return Err(unsupported(path));
        }
        if matches!(history.event, ast::HistoryEvent::LifeChanged) {
            return life_history(history, Binding::new(id, self.scope), path);
        }
        if history.r#where.is_some() {
            return Err(unsupported(path));
        }
        if matches!(history.event, ast::HistoryEvent::UbActivated) {
            return Ok(super::super::history_turn::ub_query(
                Binding::new(id, self.scope),
                player,
                history.exclude.is_some(),
            ));
        }
        if matches!(history.event, ast::HistoryEvent::Played) {
            return self.played_history(history, id, path);
        }
        let subject = match &history.sel {
            None => None,
            Some(ast::HistorySubject::Single(subject)) => Some(subject),
            Some(ast::HistorySubject::Union(_)) => return Err(unsupported(path)),
        };
        let mut filter = super::movement::movement_filter(
            own,
            false,
            subject,
            false,
            path,
            super::movement::FilterSupport::History,
        )?;
        let kind = match history.event {
            ast::HistoryEvent::Attacked => SubjectHistoryKind::Attack,
            ast::HistoryEvent::Evolved => SubjectHistoryKind::Evolve,
            ast::HistoryEvent::Destroyed => SubjectHistoryKind::Destroy,
            ast::HistoryEvent::LeftField => SubjectHistoryKind::Leave,
            ast::HistoryEvent::Moved => {
                if history.who.is_some() {
                    return Err(unsupported(path));
                }
                let from = history.from.as_ref().ok_or_else(|| unsupported(path))?;
                filter.own = match from {
                    ast::HistoryOrigin::Zone(ast::FieldOrigin::Field) => None,
                    ast::HistoryOrigin::Owned {
                        who,
                        zone: ast::FieldOrigin::Field,
                    } => Some(matches!(who, ast::LeaderSide::Controller)),
                    ast::HistoryOrigin::Hand(_) | ast::HistoryOrigin::Ex(_) => {
                        return Err(unsupported(path));
                    }
                };
                match history.to {
                    Some(ast::DepartureDestination::Cemetery) => SubjectHistoryKind::Cemetery,
                    Some(ast::DepartureDestination::Hand) => SubjectHistoryKind::Hand,
                    None => SubjectHistoryKind::Leave,
                }
            }
            ast::HistoryEvent::Banished
            | ast::HistoryEvent::Played
            | ast::HistoryEvent::Discarded
            | ast::HistoryEvent::UbActivated
            | ast::HistoryEvent::LimitBreak
            | ast::HistoryEvent::LifeChanged
            | ast::HistoryEvent::AbilityPlayed => {
                return Err(unsupported(path));
            }
        };
        if !matches!(history.event, ast::HistoryEvent::Moved)
            && (history.from.is_some() || history.to.is_some())
        {
            return Err(unsupported(path));
        }
        Ok(subject_query(kind, id, self.scope, &filter))
    }

    fn followed_exists(
        &mut self,
        query: &ast::FollowedQuery,
        path: &str,
    ) -> Result<Expr<Bool>, LoweringError> {
        let binding = Binding::new(self.allocator.id(path)?, self.card_allocator.scope(path)?);
        let output = self
            .local
            .field_outputs
            .get(&query.r#in.follow)
            .ok_or_else(|| unsupported(path))?;
        let objects = if query
            .keyword
            .is_some_and(|keyword| keyword.0 == super::super::KeywordId::Ward)
            && query.kind.is_none()
            && query.r#trait.is_none()
        {
            super::super::follow_keyword::selector(output.receipt.clone(), binding)
        } else {
            Selector::Filter {
                input: Box::new(Selector::MoveAfter {
                    receipt: output.receipt.clone(),
                    permission: super::super::FollowPermission::SameEffectExplicitReference {},
                }),
                binding,
                predicate: Box::new(super::selection::field_filter(
                    &super::selection::ObjectFilter {
                        kind: query.kind.as_ref().map(super::search::card_kind),
                        trait_id: query.r#trait.as_deref(),
                        keyword: query.keyword.map(|keyword| keyword.0),
                        ..super::selection::ObjectFilter::default()
                    },
                    binding,
                )),
            }
        };
        Ok(Expr::Compute(Box::new(Predicate::Exists { objects })))
    }

    fn public_exists(
        &mut self,
        query: &ast::ExistsQuery,
        path: &str,
    ) -> Result<Expr<Bool>, LoweringError> {
        if let ast::ExistsQuery::Followed(followed) = query {
            return self.followed_exists(followed, path);
        }
        let binding = Binding::new(self.allocator.id(path)?, self.card_allocator.scope(path)?);
        let ast::ExistsQuery::Public(query) = query else {
            let ast::ExistsQuery::Selected(query) = query else {
                return Err(unsupported(path));
            };
            let input = if let Some(reference) = self
                .local
                .targets
                .get(&query.reference)
                .copied()
                .filter(|_| !self.local.observed_targets.contains(&query.reference))
            {
                Selector::Bound { reference }
            } else if query.reference == "it" {
                // 「場に出たフォロワーが…なら」: the event subject in the generation the event saw.
                self.objects(&ast::Objects::Bound(query.reference.clone()), path)?
            } else {
                return Err(unsupported(path));
            };
            return Ok(Expr::Compute(Box::new(Predicate::Exists {
                objects: Selector::Filter {
                    input: Box::new(input),
                    binding,
                    predicate: Box::new(super::selection::field_filter(
                        &super::selection::ObjectFilter::from(query),
                        binding,
                    )),
                },
            })));
        };
        let objects = super::costs::named_public_query(query, binding, path)?;
        Ok(Expr::Compute(Box::new(Predicate::Exists { objects })))
    }

    fn body_life(
        &mut self,
        hp_of: &ast::BodyStatReference,
        path: &str,
    ) -> Result<Expr<Int>, LoweringError> {
        match hp_of {
            ast::BodyStatReference::This => Ok(this_number(
                &ast::This::This,
                Some(Stat::Life),
                CharacteristicView::Effective,
                self.source_stats,
            )),
            ast::BodyStatReference::AttackTarget => {
                Ok(Expr::Compute(Box::new(IntOperation::Sum {
                    objects: self.attack_target_objects(path)?,
                    property: super::super::NumericProperty::Life,
                })))
            }
        }
    }

    pub(super) fn paid_condition(
        &self,
        paid: &ast::PaidReceipt,
        path: &str,
    ) -> Result<Expr<Bool>, LoweringError> {
        Ok(Expr::Frozen(Box::new(
            super::super::BoolFrozen::PaymentComplete {
                receipt: self.payment_reference(&paid.receipt, path)?,
            },
        )))
    }

    fn payment_reference(
        &self,
        name: &str,
        path: &str,
    ) -> Result<super::super::PaymentReference, LoweringError> {
        if let Some(receipt) = self.local.payments.get(name) {
            return Ok(super::super::PaymentReference::Local {
                receipt: super::super::ReceiptReference::new(*receipt),
            });
        }
        let (bound_name, reference) = self
            .payment_result
            .as_ref()
            .ok_or_else(|| unsupported(path))?;
        if bound_name != name {
            return Err(unsupported(path));
        }
        Ok(reference.clone())
    }

    fn paid_amount(&self, name: &str, path: &str) -> Result<Expr<Int>, LoweringError> {
        if let Some(receipt) = self.receipt_reads.paid_counters.get(name) {
            return Ok(Expr::Compute(Box::new(IntOperation::FromNat {
                value: Expr::Frozen(Box::new(NatFrozen::ReceiptActual {
                    receipt: super::super::MeasuredReceipt::Counters {
                        receipt: super::super::ReceiptReference::new(*receipt),
                    },
                })),
            })));
        }

        if let Some(receipt) = self.receipt_reads.paid_material_acts.get(name) {
            return Ok(Expr::Frozen(Box::new(IntFrozen::PaidMaterialActs {
                receipt: super::super::ReceiptReference::new(*receipt),
            })));
        }
        Ok(Expr::Compute(Box::new(IntOperation::FromNat {
            value: Expr::Frozen(Box::new(NatFrozen::ReceiptActual {
                receipt: super::super::MeasuredReceipt::Payment {
                    receipt: self.payment_reference(name, path)?,
                    unit: super::super::QuantityUnit::Cards,
                },
            })),
        })))
    }

    fn history_sum_number(
        &mut self,
        history_sum: &ast::HistorySum,
        path: &str,
    ) -> Result<Expr<Int>, LoweringError> {
        let history_sum = match history_sum {
            ast::HistorySum::Life(life) => life,
            ast::HistorySum::Payment(payment) => {
                let ast::PaymentHistoryEvent::Payment = payment.event;
                let ast::ThisTurn::ThisTurn = payment.window;
                let ast::EarthRiteKind::EarthRite = payment.r#where.cost_kind;
                let ast::PaymentHistoryField::RemovedStack = payment.field;
                // Printed cards only read their controller's own Earth Rite total.
                if !matches!(payment.who, ast::LeaderSide::Controller) {
                    return Err(unsupported(path));
                }
                return Ok(Expr::Live(Box::new(IntRead::HistorySum {
                    query: super::super::history_turn::earth_rite_stack_query(
                        Binding::new(self.allocator.id(path)?, self.scope),
                        Binding::new(self.allocator.id(path)?, self.scope),
                    ),
                })));
            }
        };
        if !matches!(history_sum.r#where.direction, ast::LifeDirection::Up) {
            return Err(unsupported(path));
        }
        let ast::LifeHistoryEvent::LifeChanged = history_sum.event;
        let ast::ThisTurn::ThisTurn = history_sum.window;
        let ast::LifeHistoryField::Delta = history_sum.field;
        let event = Binding::new(self.allocator.id(path)?, self.scope);
        let query = super::super::history_turn::life_query(
            event,
            super::super::events::life::LifeFilter {
                crosses_zero: false,
                own: Some(matches!(history_sum.who, ast::LeaderSide::Controller)),
                up: Some(true),
                own_turn: None,
            },
        );
        let EventPattern::LifeChange { predicate, .. } = query.pattern else {
            return Err(unsupported(path));
        };
        Ok(Expr::Live(Box::new(IntRead::HistorySum {
            query: super::super::NumericHistoryQuery::LifeDelta {
                event,
                predicate,
                window: query.window,
                include_execution: query.include_execution,
            },
        })))
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Numeric variants share the checked body expression environment."
    )]
    pub(super) fn number(
        &mut self,
        value: &ast::Number,
        path: &str,
        active: &mut BTreeSet<String>,
    ) -> Result<Expr<Int>, LoweringError> {
        match value {
            ast::Number::ZoneFree { zone_free } => {
                let ast::SelfPlayer::Controller = zone_free.who;
                Ok(Expr::Compute(Box::new(IntOperation::FromNat {
                    value: Expr::Live(Box::new(NatRead::ZoneCapacity {
                        player: PlayerRef::Controller {},
                        zone: match zone_free.zone {
                            ast::CapacityZone::Field => super::super::CapacityZone::Field,
                            ast::CapacityZone::Ex => super::super::CapacityZone::Ex,
                        },
                        property: super::super::CapacityProperty::Free,
                    })),
                })))
            }
            ast::Number::Counter { counter } => Ok(counter_number(counter, self.counter_read_view)),
            ast::Number::Power { power_of } => match power_of {
                ast::Observation::Binding(name) if name == "it" => {
                    self.subject_number(Some(Stat::Attack), false, path)
                }
                ast::Observation::Binding(name) if name == "this" => Ok(this_number(
                    &ast::This::This,
                    Some(Stat::Attack),
                    CharacteristicView::Effective,
                    self.source_stats,
                )),
                ast::Observation::Before { objects_of, .. } => self.paid_material_number(
                    objects_of,
                    super::super::NumericProperty::Attack,
                    path,
                ),
                // 「前者の攻撃力」: the chosen object's attack when read, after earlier buffs.
                ast::Observation::Binding(name)
                    if self.single_targets.contains(name)
                        || self.cemetery_targets.contains(name) =>
                {
                    let reference = self
                        .local
                        .targets
                        .get(name)
                        .copied()
                        .ok_or_else(|| unsupported(path))?;
                    Ok(Expr::Compute(Box::new(IntOperation::Sum {
                        objects: Selector::Bound { reference },
                        property: super::super::NumericProperty::Attack,
                    })))
                }
                ast::Observation::Binding(_) => Err(unsupported(path)),
            },
            // "The second's attack": a single-object role of one distinct target selection.
            ast::Number::PowerRole { power_of } => {
                let key = (power_of.role.of.clone(), power_of.role.name.clone());
                if !self.single_roles.contains(&key) {
                    return Err(unsupported(path));
                }
                let reference = self
                    .target_roles
                    .get(&key)
                    .copied()
                    .ok_or_else(|| unsupported(path))?;
                Ok(Expr::Compute(Box::new(IntOperation::Sum {
                    objects: Selector::Bound { reference },
                    property: super::super::NumericProperty::Attack,
                })))
            }
            ast::Number::Life { hp_of } => self.body_life(hp_of, path),
            ast::Number::Cost { cost_of } => match cost_of {
                ast::Observation::Binding(name) if name == "it" => {
                    self.subject_number(None, false, path)
                }
                ast::Observation::Binding(name) if name == "this" => Ok(this_number(
                    &ast::This::This,
                    None,
                    CharacteristicView::Effective,
                    self.source_stats,
                )),
                ast::Observation::Before { objects_of, .. } => {
                    if self.receipt_reads.paid_materials.contains_key(objects_of) {
                        self.paid_material_number(
                            objects_of,
                            super::super::NumericProperty::Cost,
                            path,
                        )
                    } else {
                        self.discarded_cost(objects_of, path)
                    }
                }
                ast::Observation::Binding(_) => Err(unsupported(path)),
            },
            ast::Number::OriginalCost { orig_cost_of } => match orig_cost_of {
                ast::Observation::Binding(name) if name == "it" => {
                    self.subject_number(None, true, path)
                }
                ast::Observation::Binding(name) if name == "this" => Ok(this_number(
                    &ast::This::This,
                    None,
                    CharacteristicView::Original,
                    self.source_stats,
                )),
                // 「選んだフォロワーの元のコスト」: printed, so it survives the target leaving.
                ast::Observation::Binding(name)
                    if self.single_targets.contains(name)
                        || self.cemetery_targets.contains(name) =>
                {
                    let reference = self
                        .local
                        .targets
                        .get(name)
                        .copied()
                        .ok_or_else(|| unsupported(path))?;
                    Ok(Expr::Compute(Box::new(IntOperation::Sum {
                        objects: Selector::Bound { reference },
                        property: super::super::NumericProperty::OriginalCost,
                    })))
                }
                ast::Observation::Before { objects_of, .. }
                    if self.is_mill_receipt(objects_of)
                        || self.banish_receipt(objects_of, path).is_ok() =>
                {
                    self.moved_original_cost(objects_of, path)
                }
                ast::Observation::Before { objects_of, .. } => self.paid_material_number(
                    objects_of,
                    super::super::NumericProperty::OriginalCost,
                    path,
                ),
                ast::Observation::Binding(_) => Err(unsupported(path)),
            },
            ast::Number::HistoryCount { history_count } => {
                if history_count.at_least.is_some() {
                    return Err(unsupported(path));
                }
                self.history_number(history_count, path)
            }
            ast::Number::ReceiptCount { count } => self.receipt_count(count, path),
            ast::Number::CountOf { count_of } => self.count_of(count_of, path),
            ast::Number::OriginalStat {
                original: ast::True,
            } => Err(unsupported(path)),
            ast::Number::Literal(value) => Ok(Expr::Literal(Int(*value))),
            ast::Number::PaidAmount { x_paid } => self.paid_amount(x_paid, path),
            ast::Number::Aggregate { agg } => self.aggregate(agg, path),
            ast::Number::Resolution { at, value } => match at {
                ast::NumericCaptureTime::Resolution => self.resolution_count(value, path, active),
                ast::NumericCaptureTime::Event => self.event_count(value, path, active),
            },
            ast::Number::Selection {
                at,
                selection,
                value,
            } => {
                let ast::SelectionTime::Selection = at;
                self.selected_stat(selection, value, path)
            }
            ast::Number::HistorySum { history_sum } => self.history_sum_number(history_sum, path),
            ast::Number::LeaderLife { leader_life } => {
                let player = match leader_life {
                    ast::Side::Controller => PlayerRef::Controller {},
                    ast::Side::Opponent => super::super::events::timing::opponent(),
                    ast::Side::Bound(name) => PlayerRef::Bound {
                        binding: *self.players.get(name).ok_or_else(|| unsupported(path))?,
                    },
                    ast::Side::All => return Err(unsupported(path)),
                };
                Ok(Expr::Live(Box::new(IntRead::PlayerResource {
                    player,
                    property: PlayerResource::Life,
                })))
            }
            ast::Number::Alias(name) => {
                if let Some(binding) = self.local.declared_numbers.get(name) {
                    return Ok(binding.integer());
                }
                if name == "x"
                    && let Some(parameter) = self.x
                {
                    return Ok(Expr::Compute(Box::new(IntOperation::FromNat {
                        value: Expr::Bound(parameter.binding),
                    })));
                }
                if !active.insert(name.clone()) {
                    return Err(unsupported(path));
                }
                let definition = self
                    .definitions
                    .get(name)
                    .ok_or_else(|| unsupported(path))?;
                let result = self.number(definition, path, active);
                active.remove(name);
                result
            }
            ast::Number::Plus { plus } => self.arithmetic(Arithmetic::Add, &plus[..], path, active),
            ast::Number::Minus { minus } => {
                self.arithmetic(Arithmetic::Subtract, &minus[..], path, active)
            }
            ast::Number::Times { times } => {
                self.arithmetic(Arithmetic::Multiply, &times[..], path, active)
            }
            ast::Number::HalfUp { half_up } => {
                self.arithmetic(Arithmetic::HalfUp, from_ref(half_up.as_ref()), path, active)
            }
            ast::Number::Min { min } => self.minimum(min, path, active),
            ast::Number::Per { per } => self.per(per, path, active),
            ast::Number::Event { event } => self.event_number(event, path),
            ast::Number::Dice { dice } => self
                .local
                .dice_results
                .get(dice)
                .copied()
                .map(|binding| {
                    Expr::Compute(Box::new(IntOperation::FromNat {
                        value: Expr::Bound(binding),
                    }))
                })
                .ok_or_else(|| unsupported(path)),
            ast::Number::Count { count } => self.zone_count(count, path),
            ast::Number::DistinctNames { distinct_names } => match distinct_names {
                ast::DistinctQuery::Public(query) => super::numeric::distinct_count(
                    query,
                    super::super::ObjectProperty::Names,
                    Binding::new(self.allocator.id(path)?, self.card_allocator.scope(path)?),
                    path,
                ),
                ast::DistinctQuery::Receipt { r#in } => Ok(super::numeric::aggregate_count(
                    self.public_observation(&r#in.objects_of, path)?,
                    Some(super::super::ObjectProperty::Names),
                )),
            },
            ast::Number::DistinctOriginalCosts {
                distinct_orig_costs,
            } => match distinct_orig_costs {
                ast::DistinctQuery::Public(query) => super::numeric::distinct_count(
                    query,
                    super::super::ObjectProperty::Cost,
                    Binding::new(self.allocator.id(path)?, self.card_allocator.scope(path)?),
                    path,
                ),
                ast::DistinctQuery::Receipt { r#in } => self.receipt_original_costs(r#in, path),
            },
            ast::Number::TurnOrdinal { turn_number } => Ok(turn_ordinal(turn_number.who)),
            ast::Number::Resource { resource } => Ok(player_resource(
                resource.who,
                match resource.kind {
                    ast::PpResource::Pp => PlayerResource::PpCurrent,
                    ast::PpResource::PpMax => PlayerResource::PpMaximum,
                    ast::PpResource::Ep => PlayerResource::Ep,
                    ast::PpResource::Sep => PlayerResource::Sep,
                },
            )),
        }
    }

    fn minimum(
        &mut self,
        operands: &[ast::Number],
        path: &str,
        active: &mut BTreeSet<String>,
    ) -> Result<Expr<Int>, LoweringError> {
        if operands.is_empty() {
            return Err(unsupported(path));
        }
        self.arithmetic(Arithmetic::Minimum, operands, path, active)
    }

    /// 「N枚につき」 rounds down; the IR also requires a positive literal divisor.
    fn per(
        &mut self,
        per: &ast::Per,
        path: &str,
        active: &mut BTreeSet<String>,
    ) -> Result<Expr<Int>, LoweringError> {
        let unit = i64::try_from(per.unit)
            .ok()
            .filter(|unit| *unit > 0)
            .ok_or_else(|| unsupported(path))?;
        Ok(Expr::Compute(Box::new(IntOperation::Arithmetic {
            operation: Arithmetic::FloorDivide,
            arguments: vec![
                self.number(&per.of, path, active)?,
                Expr::Literal(Int(unit)),
            ],
        })))
    }

    fn event_number(
        &self,
        field: &ast::EventNumber,
        path: &str,
    ) -> Result<Expr<Int>, LoweringError> {
        if matches!(field, ast::EventNumber::Value) {
            return self
                .dice_event
                .map(|event| {
                    Expr::Compute(Box::new(IntOperation::FromNat {
                        value: Expr::Frozen(Box::new(NatFrozen::DiceValue { event })),
                    }))
                })
                .ok_or_else(|| unsupported(path));
        }
        if let Some(trigger) = &self.event_trigger
            && let TriggerCondition::Event {
                pattern: EventPattern::Move { binding, predicate },
            } = &trigger.on
            && ExDepartureFilter::parse(*binding, predicate).is_some()
        {
            return Ok(Expr::Frozen(Box::new(IntFrozen::MoveBatchCount {
                event: *binding,
            })));
        }
        self.damage_event
            .map(|event| Expr::Frozen(Box::new(IntFrozen::DamageAmount { event })))
            .ok_or_else(|| unsupported(path))
    }

    fn arithmetic(
        &mut self,
        operation: Arithmetic,
        operands: &[ast::Number],
        path: &str,
        active: &mut BTreeSet<String>,
    ) -> Result<Expr<Int>, LoweringError> {
        Ok(Expr::Compute(Box::new(IntOperation::Arithmetic {
            operation,
            arguments: operands
                .iter()
                .map(|operand| self.number(operand, path, active))
                .collect::<Result<_, _>>()?,
        })))
    }

    pub(super) fn zone_count(
        &mut self,
        count: &ast::CountQuery,
        path: &str,
    ) -> Result<Expr<Int>, LoweringError> {
        Ok(super::numeric::aggregate_count(
            self.counted_objects(count, path)?,
            None,
        ))
    }

    pub(super) fn counted_objects(
        &mut self,
        count: &ast::CountQuery,
        path: &str,
    ) -> Result<Selector, LoweringError> {
        if count.acted.is_some() && !matches!(count.zone, ast::CountZone::Field) {
            return Err(unsupported(path));
        }
        if matches!(count.kind, Some(ast::CountKind::Crest))
            && (!matches!(count.zone, ast::CountZone::Ex)
                || !matches!(count.who, ast::Side::Controller))
        {
            return Err(unsupported(path));
        }
        let filtered = count.face_up.is_some()
            || count.class.is_some()
            || count.not_class.is_some()
            || count.keyword.is_some()
            || count.other
            || count.kind.is_some()
            || count.r#trait.is_some()
            || count.traits_any.is_some()
            || count.name.is_some()
            || !count.names.is_empty()
            || count.name_contains.is_some()
            || count.orig_cost_eq.is_some()
            || count.orig_cost_ge.is_some()
            || count.token.is_some()
            || count.not_token.is_some();
        if !matches!(
            (count.token, count.not_token),
            (None | Some(true), None) | (None, Some(true))
        ) {
            return Err(unsupported(path));
        }
        if matches!(
            count.zone,
            ast::CountZone::Hand | ast::CountZone::Deck | ast::CountZone::Banish
        ) && filtered
        {
            return Err(unsupported(path));
        }
        if matches!(count.zone, ast::CountZone::EvolveDeck)
            && (!matches!(count.who, ast::Side::Controller) || count.traits_any.is_some())
        {
            return Err(unsupported(path));
        }
        // A count can be nested inside another candidate predicate.
        let binding = Binding::new(self.allocator.id(path)?, self.card_allocator.scope(path)?);
        if [count.orig_cost_eq, count.orig_cost_ge]
            .into_iter()
            .flatten()
            .any(|cost| i64::try_from(cost).is_err())
        {
            return Err(unsupported(path));
        }
        let predicate =
            super::selection::field_filter(&super::selection::ObjectFilter::from(count), binding);
        let (relation, relative_to) = self.side_set(&count.who, path)?;
        let selector = Selector::Zone {
            players: PlayerSet {
                relation,
                relative_to,
                cardinality: Cardinality {
                    minimum: Nat(u64::from(!matches!(count.who, ast::Side::All))),
                    maximum: (!matches!(count.who, ast::Side::All)).then_some(Nat(1)),
                },
                text_quantifier: if matches!(count.who, ast::Side::All) {
                    TextQuantifier::All
                } else {
                    TextQuantifier::Implicit
                },
            },
            zone: match count.zone {
                ast::CountZone::Field => ZoneKind::Field,
                ast::CountZone::Ex => ZoneKind::Ex,
                ast::CountZone::EvolveDeck => ZoneKind::Evolve,
                ast::CountZone::Deck => ZoneKind::Deck,
                ast::CountZone::Hand => ZoneKind::Hand,
                ast::CountZone::Cemetery => ZoneKind::Cemetery,
                ast::CountZone::Banish => ZoneKind::Banish,
            },
            view: SelectionView::Current {},
            binding,
            predicate: Box::new(predicate),
        };
        let selector = if count.other {
            Selector::Difference {
                input: Box::new(selector),
                except: Box::new(super::numeric::holder()),
            }
        } else {
            selector
        };
        Ok(selector)
    }
}

fn this_number(
    reference: &ast::This,
    property: Option<Stat>,
    view: CharacteristicView,
    source_stats: super::SourceStats,
) -> Expr<Int> {
    let ast::This::This = reference;
    // A persistent provider reads its current public stats without an occurrence snapshot.
    let object = if matches!(source_stats, super::SourceStats::Current)
        && property.is_some()
        && view == CharacteristicView::Effective
    {
        ObjectView::Current {
            object: Box::new(ObjectOperand::SourceHolder {}),
        }
    } else {
        ObjectView::SourceInformation {}
    };
    let information = match property {
        Some(property) => NumberRead::Stats {
            object,
            property,
            view,
        },
        None => NumberRead::Cost { object, view },
    };
    Expr::Compute(Box::new(IntOperation::InformationOrZero { information }))
}

fn counter_number(counter: &ast::CounterRead, view: CounterReadView) -> Expr<Int> {
    let ast::This::This = counter.on;
    if matches!(view, CounterReadView::SourceInformation) {
        return Expr::Compute(Box::new(IntOperation::FromNat {
            value: Expr::Frozen(Box::new(NatFrozen::SnapshotCounter {
                object: Expr::Frozen(Box::new(SnapshotFields::SourceInformation {})),
                kind: CounterKind(counter.name.clone()),
            })),
        }));
    }
    Expr::Compute(Box::new(IntOperation::FromNat {
        value: Expr::Live(Box::new(NatRead::Counter {
            holder: super::counters::holder(),
            kind: CounterKind(counter.name.clone()),
        })),
    }))
}

fn turn_ordinal(who: ast::LeaderSide) -> Expr<Int> {
    Expr::Compute(Box::new(IntOperation::FromNat {
        value: Expr::Live(Box::new(NatRead::TurnOrdinal {
            player: match who {
                ast::LeaderSide::Controller => PlayerRef::Controller {},
                ast::LeaderSide::Opponent => super::super::events::timing::opponent(),
            },
        })),
    }))
}

fn player_resource(who: ast::LeaderSide, property: PlayerResource) -> Expr<Int> {
    Expr::Live(Box::new(IntRead::PlayerResource {
        player: match who {
            ast::LeaderSide::Controller => PlayerRef::Controller {},
            ast::LeaderSide::Opponent => super::super::events::timing::opponent(),
        },
        property,
    }))
}
