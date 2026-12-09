use super::super::grant::{EffectiveAbility, GrantOrigin};
use super::super::observation::{EffectOrigin, ObjectLink};
use super::super::source::SourceSnapshot;
use super::super::{Execution, InstructionOutcome, Slot, admission, player_id, seat_name};
use super::{Ability, Game, Located, Result, unsupported};
use crate::game::damage::{DamageReplacement, damage_flags};
use crate::game::internal::duration::{EffectEnd, TurnInterval};
use crate::game::object_table::ObjectSlot;
use crate::game::player::ObjectHandle;
use crate::game::player::Viewer;
use crate::game::player::observation::InstalledEffect;
use crate::game::player::observation::seat;
use crate::ir::ObjectRelation;
use crate::ir::prevention::{
    DamageSource, Prevention, Recipients, damage_multiplier, holder_counter_step,
    lasting_object_cap, lasting_object_increase, own_leader, projection, whole_turn_leader_rewrite,
};
use crate::ir::removal_restrictions as holder_removal;
use crate::ir::static_declarations::{self, Family};
use crate::ir::{
    AbilityKind, AbilityOrigin, AbilityQualification, AbilitySource, Action, BatchPolicy, Bool,
    Control, DamageAmount, DamageFlags, DamageKind, DurationEnd, Effect, EventRewrite, ExecutionId,
    Expr, FaceId, InstallationSubjects, InstallationTime, Instruction, InstructionContext,
    InstructionId, Int, Interval, Node, ObjectOperand, ObjectRef, ObjectView, PlayerId, PlayerRef,
    Program, ProposedEventPattern, ReceiptId, RecipientSet, Requirement, Requirements, Selector,
    TimeAnchor, ZoneKind,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

fn opposing_damage_controller(hit: &Value, provider: PlayerId) -> Result<bool> {
    let controller = hit["controller"]
        .as_str()
        .ok_or_else(|| unsupported("proposed ability damage controller"))?;
    let controller = player_id(controller)
        .map_err(|_invalid_seat| unsupported("proposed ability damage controller"))?;
    Ok(controller != provider)
}

fn damage_source_matches(
    filter: Option<DamageSource<'_>>,
    execution: &Execution,
    game: &Game,
    source: &str,
    hit: &Value,
    snapshot: Option<&SourceSnapshot>,
) -> Result<bool> {
    match filter {
        None => Ok(true),
        Some(DamageSource::Objects(objects)) => source_matches(
            execution,
            game,
            objects,
            source,
            hit["source_generation"].as_u64(),
        ),
        Some(DamageSource::OpponentController) => {
            opposing_damage_controller(hit, execution.context.controller)
        }
        Some(DamageSource::Characteristics(filter)) => {
            let snapshot =
                snapshot.ok_or_else(|| unsupported("missing damage source information"))?;
            let own = !opposing_damage_controller(hit, execution.context.controller)?;
            Ok(own == filter.own
                && snapshot.subject.kind == Some(filter.kind)
                && filter.trait_id.matches_any(&snapshot.subject.traits))
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Member {
    link: ObjectLink,
    id: String,
    generation: u64,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
enum Kind {
    Any,
    Attack,
    Combat,
    Ability,
}
impl From<DamageKind> for Kind {
    fn from(kind: DamageKind) -> Self {
        match kind {
            DamageKind::Any => Self::Any,
            DamageKind::Attack => Self::Attack,
            DamageKind::Combat => Self::Combat,
            DamageKind::Ability => Self::Ability,
        }
    }
}
impl Kind {
    fn matches(self, hit: &Value) -> bool {
        match self {
            Self::Any => true,
            Self::Attack => damage_flags(hit) == DamageFlags::Attack,
            Self::Combat => matches!(
                damage_flags(hit),
                DamageFlags::Combat | DamageFlags::AttackCombat
            ),
            Self::Ability => hit["battle"] != true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
enum Targets {
    Objects(Vec<Member>),
    Leaders(Vec<String>),
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
enum Rewrite {
    Prevent,
    Add(i64),
    /// Each single damage of at least the first amount becomes the second.
    Cap(u64, u64),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(in crate::game) struct Label {
    pub(in crate::game) card: String,
    pub(in crate::game) name: String,
    pub(in crate::game) line: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(in crate::game) struct PreventionState {
    origin: EffectOrigin,
    effect: u64,
    execution: u64,
    recipients: Option<Targets>,
    sources: Option<Vec<Member>>,
    kind: Kind,
    end: EffectEnd,
    /// 「…と次の相手のターン中」 keeps the effect after its own turn ends.
    #[serde(default)]
    interval: Option<TurnInterval>,
    #[serde(default = "main_period")]
    main_live: bool,
    remaining: Option<u64>,
    rewrite: Rewrite,
    label: Label,
    /// 「それは『これが受ける…ダメージを…にする』を持つ」 is an ability the recipient gains, so a
    /// later loss of all abilities removes it like any other installed grant.
    #[serde(default)]
    granted: Option<GrantOrigin>,
}

const fn main_period() -> bool {
    true
}

impl PreventionState {
    fn active(&self) -> bool {
        self.main_live || self.interval.is_some_and(TurnInterval::active)
    }
}

pub(super) fn is_static(ability: &Ability) -> bool {
    ability.kind == AbilityKind::Static
        && matches!(ability.source.origin, AbilityOrigin::Printed { .. })
        && !ability.declarations.is_empty()
        && ability
            .declarations
            .iter()
            .all(|effect| projection(effect).is_some())
}

fn recipient_matches(
    recipients: Option<&Recipients<'_>>,
    execution: &Execution,
    game: &Game,
    target: &str,
) -> Result<bool> {
    Ok(match recipients {
        None => true,
        Some(Recipients::Objects(objects)) => {
            !target.ends_with(".leader")
                && execution
                    .objects(game, objects)?
                    .contains(&execution.reference(game, target)?)
        }
        Some(Recipients::Leaders(players)) => match target.strip_suffix(".leader") {
            Some(seat) => execution
                .players(game, players)?
                .contains(&player_id(seat)?),
            None => false,
        },
    })
}

fn check_equipment(shape: &Prevention<'_>) -> Result<()> {
    let host = |objects: &Selector| {
        matches!(objects, Selector::Relation {
        object: ObjectView::Current { object }, relation: ObjectRelation::Equipment
    } if object.as_ref() == &ObjectOperand::SourceHolder {})
    };
    let on_host = match (&shape.recipients, shape.damage_source) {
        (Some(Recipients::Objects(objects)), None) => host(objects),
        (None, Some(DamageSource::Objects(objects))) => host(objects),
        _ => false,
    };
    if !on_host
        || shape.condition != &Expr::Literal(Bool(true))
        || shape.kind != DamageKind::Any
        || !matches!(
            shape.rewrite,
            EventRewrite::AddDamage {
                amount: Expr::Literal(_)
            }
        )
    {
        return Err(unsupported("unconditional equipment host damage modifier"));
    }
    Ok(())
}

fn check_static_source(shape: &Prevention<'_>, origin: &AbilitySource) -> Result<()> {
    if shape.source != origin
        || shape.duration.end != (DurationEnd::NoTemporalExpiry {})
        || shape.duration.anchor != (TimeAnchor::Installation {})
        || shape.duration.usage.is_some()
        || shape.usage.is_some()
        || !shape.duration.intervals.is_empty()
    {
        return Err(unsupported("static damage prevention lifetime"));
    }
    Ok(())
}

// Prevention unions must not widen the shared numeric selector mask.
fn object_recipients(objects: &Selector) -> RecipientSet {
    match objects {
        Selector::Union { sets } => RecipientSet::Union {
            sets: sets.iter().map(object_recipients).collect(),
        },
        objects => RecipientSet::Objects {
            objects: objects.clone(),
        },
    }
}

pub(super) fn check(located: &Located<Ability>, declarations: &[Effect]) -> Result<()> {
    let ability = &located.node;
    if ability.kind != AbilityKind::Static
        || !matches!(ability.source.origin, AbilityOrigin::Printed { .. })
        || ability.declarations.is_empty()
        || !matches!(
            ability.active_zones.as_slice(),
            [ZoneKind::Field | ZoneKind::Equipment]
        )
        || ability.qualification != AbilityQualification::Ordinary
        || ability.source.holder != (ObjectOperand::SourceHolder {})
        || ability.source.controller != (PlayerRef::Controller {})
        || ability.play.is_some()
        || ability.trigger.is_some()
        || ability.body.is_some()
        || !ability.event_captures.is_empty()
    {
        return Err(unsupported("static damage prevention header"));
    }
    for effect in declarations {
        let shape = projection(effect).ok_or_else(|| unsupported("static damage prevention"))?;
        check_static_source(&shape, &ability.source)?;
        if matches!(shape.rewrite, EventRewrite::DamageToHolder {})
            && ability.active_zones != [ZoneKind::Field]
        {
            return Err(unsupported(
                "damage replacement holder must be on the field",
            ));
        }
        let equipment = ability.active_zones == [ZoneKind::Equipment];
        if equipment {
            check_equipment(&shape)?;
        }
        let mut sets = Vec::new();
        if let Some(recipients) = shape.recipients {
            sets.push(match recipients {
                Recipients::Objects(objects) => object_recipients(objects),
                Recipients::Leaders(players) => RecipientSet::Leaders {
                    players: players.clone(),
                },
            });
        }
        if let Some(DamageSource::Objects(objects)) = shape.damage_source {
            sets.push(object_recipients(objects));
        }
        if equipment {
            // Both validated relation ends are public field followers, not the equipment itself.
            for set in &mut sets {
                *set = RecipientSet::Objects {
                    objects: Selector::Objects {
                        objects: vec![ObjectOperand::SourceHolder {}],
                    },
                };
            }
        }
        let body = Program {
            scope: ability.scope,
            steps: sets
                .into_iter()
                .zip(1_u64..)
                .map(|(recipients, id)| Located {
                    source: located.source.clone(),
                    node: Node::Instruction {
                        instruction: Box::new(Instruction {
                            id: InstructionId(id),
                            actor: PlayerRef::Controller {},
                            source: ability.source.clone(),
                            precondition: None,
                            context: InstructionContext::Effect,
                            receipt: ReceiptId(id),
                            action: Action::Damage {
                                recipients,
                                amount: DamageAmount::Uniform {
                                    amount: Expr::Literal(Int(0)),
                                },
                                flags: DamageFlags::Ability,
                                source: ObjectView::SourceInformation {},
                                batch: BatchPolicy::Instruction {},
                            },
                        }),
                    },
                })
                .collect(),
        };
        let program = Program {
            scope: ability.scope,
            steps: vec![Located {
                source: located.source.clone(),
                node: Node::Control {
                    control: Control::If {
                        condition: shape.condition.clone(),
                        then_body: body,
                        else_body: None,
                    },
                },
            }],
        };
        // Reuse ordinary selector and predicate admission without executing a dummy hit.
        admission::check_card(&program, &located.source, &ability.source, None)?;
    }
    Ok(())
}

pub(in crate::game::internal) fn check_install(
    action: &Action,
    origin: &AbilitySource,
) -> Result<()> {
    let Action::InstallEffect {
        subjects,
        capture: InstallationTime::InstructionStart,
        effect,
        duration,
    } = action
    else {
        return Err(unsupported("damage prevention installation"));
    };
    let shape = projection(effect).ok_or_else(|| unsupported("damage prevention shape"))?;
    let leader_rewrite = matches!(subjects, InstallationSubjects::Players { .. })
        && whole_turn_leader_rewrite(&shape);
    let object_cap =
        matches!(subjects, InstallationSubjects::Objects { .. }) && lasting_object_cap(&shape);
    let object_increase =
        matches!(subjects, InstallationSubjects::Objects { .. }) && lasting_object_increase(&shape);
    if !matches!(shape.rewrite, EventRewrite::PreventDamage { .. })
        && shape.usage.is_none()
        && !leader_rewrite
        && !object_cap
        && !object_increase
    {
        return Err(unsupported("installed numeric damage replacement"));
    }
    let captured = match subjects {
        InstallationSubjects::Objects { objects, affected } => {
            if !matches!(shape.rewrite, EventRewrite::PreventDamage { .. })
                && !object_cap
                && !object_increase
            {
                return Err(unsupported("object damage prevention rewrite"));
            }
            if shape.usage.is_some()
                && !matches!(objects, Selector::Objects { objects } if objects.len() == 1)
            {
                return Err(unsupported("one next-damage recipient"));
            }
            let targets = Selector::Bound {
                reference: *affected,
            };
            match (shape.recipients, shape.damage_source) {
                (Some(Recipients::Objects(filter)), None)
                | (None, Some(DamageSource::Objects(filter))) => *filter == targets,
                _ => false,
            }
        }
        InstallationSubjects::Players { players, .. } => {
            (shape.usage.is_some() || leader_rewrite)
                && *players == own_leader()
                && matches!(shape.recipients, Some(Recipients::Leaders(expected)) if expected == players)
                && shape.damage_source.is_none()
        }
    };
    let object_prevention_interval = matches!(subjects, InstallationSubjects::Objects { .. })
        && matches!(shape.rewrite, EventRewrite::PreventDamage { .. })
        && shape.usage.is_none()
        && duration.end == (DurationEnd::CurrentTurnEnd {})
        && matches!(
            duration.intervals.as_slice(),
            [Interval::DuringNextTurn { .. }]
        );
    if !captured
        || shape.source != origin
        || shape.duration != duration
        || shape.condition != &Expr::Literal(Bool(true))
        || duration.anchor != (TimeAnchor::Installation {})
        || duration.usage.is_some()
        || (!duration.intervals.is_empty() && !object_cap && !object_prevention_interval)
        || !matches!(
            duration.end,
            DurationEnd::CurrentTurnEnd {}
                | DurationEnd::NextTurnEnd { .. }
                | DurationEnd::EndResolution {}
                | DurationEnd::NoTemporalExpiry {}
        )
        || (shape.usage.is_some() && duration.end != (DurationEnd::CurrentTurnEnd {}))
    {
        return Err(unsupported(
            "installed damage prevention capture or lifetime",
        ));
    }
    Ok(())
}

fn frozen(execution: &Execution, game: &Game, members: &[ObjectRef]) -> Result<Vec<Member>> {
    members
        .iter()
        .copied()
        .map(|member| {
            let id = execution.object_id(member)?;
            let current = game.object(id)?;
            if current.generation != member.generation.0 || current.zone != "field" {
                return Err(unsupported("non-field prevention subject"));
            }
            Ok(Member {
                link: ObjectLink::capture(game, id, member.generation.0),
                id: id.into(),
                generation: member.generation.0,
            })
        })
        .collect()
}

fn source_matches(
    execution: &Execution,
    game: &Game,
    objects: &Selector,
    id: &str,
    generation: Option<u64>,
) -> Result<bool> {
    for member in execution.objects(game, objects)? {
        if execution.object_id(member)? == id {
            let generation =
                generation.ok_or_else(|| unsupported("damage source generation is unavailable"))?;
            if member.generation.0 == generation {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

impl Game {
    fn observed_prevention(
        &self,
        perspective: Viewer,
        effect: &PreventionState,
    ) -> Result<InstalledEffect> {
        use crate::game::player::observation::{
            EffectRecipient, InstalledChange, InstalledEffect, PreventionChange, viewer,
        };
        let recipients = effect
            .recipients
            .as_ref()
            .map(|targets| match targets {
                Targets::Objects(members) => Ok(members
                    .iter()
                    .filter_map(|member| self.prevention_member(perspective, member))
                    .map(EffectRecipient::Card)
                    .collect()),
                Targets::Leaders(players) => players
                    .iter()
                    .map(|name| {
                        Ok(EffectRecipient::Leader(viewer(
                            name.strip_suffix(".leader")
                                .ok_or_else(|| crate::invalid("prevention leader"))?,
                        )?))
                    })
                    .collect(),
            })
            .transpose()?;
        let sources = effect.sources.as_ref().map(|members| {
            members
                .iter()
                .filter_map(|member| self.prevention_member(perspective, member))
                .collect()
        });
        let live = !effect.end.source_expired(self);
        Ok(InstalledEffect {
            source: effect.origin.observed(self, perspective),
            expires: effect.end.observed()?,
            main_live: live && effect.main_live,
            intervals: effect
                .interval
                .map(TurnInterval::observed)
                .transpose()?
                .into_iter()
                .flatten()
                .collect(),
            active: live && effect.active() && effect.remaining != Some(0),
            change: InstalledChange::Prevention {
                kind: match effect.kind {
                    Kind::Any => DamageKind::Any,
                    Kind::Attack => DamageKind::Attack,
                    Kind::Combat => DamageKind::Combat,
                    Kind::Ability => DamageKind::Ability,
                },
                change: match effect.rewrite {
                    Rewrite::Prevent => PreventionChange::Prevent,
                    Rewrite::Add(amount) => PreventionChange::Add(amount),
                    Rewrite::Cap(threshold, replacement) => PreventionChange::Cap {
                        threshold,
                        replacement,
                    },
                },
                remaining: effect.remaining,
                recipients,
                sources,
            },
        })
    }

    fn prevention_member(&self, perspective: Viewer, member: &Member) -> Option<ObjectHandle> {
        member.link.observed_public(self, perspective)
    }

    pub(in crate::game::internal) fn observed_card_preventions(
        &self,
        perspective: Viewer,
        slot: ObjectSlot,
    ) -> Result<Vec<InstalledEffect>> {
        let holder = self.slot_id(slot)?;
        let object = self.object(slot)?;
        self.state.ir_preventions.iter().filter(|effect| {
            let matches = |members: &[Member]| members.iter().any(|member| member.id == holder && member.generation == object.generation);
            object.zone == "field" && (matches!(&effect.recipients, Some(Targets::Objects(members)) if matches(members)) || effect.sources.as_ref().is_some_and(|members| matches(members)))
        }).map(|effect| self.observed_prevention(perspective,effect)).collect()
    }

    pub(in crate::game::internal) fn observed_leader_preventions(
        &self,
        perspective: Viewer,
        player: Viewer,
    ) -> Result<Vec<InstalledEffect>> {
        self.state.ir_preventions.iter().filter(|effect| {
            let target = format!("{}.leader", seat(player));
            matches!(&effect.recipients, Some(Targets::Leaders(players)) if players.contains(&target)) && (player == perspective || effect.origin.observed(self,perspective).is_some())
        }).map(|effect| self.observed_prevention(perspective,effect)).collect()
    }

    pub(in crate::game::internal) fn internal_install_prevention(
        &mut self,
        execution: &mut Execution,
        instruction: &Instruction,
    ) -> Result<()> {
        check_install(&instruction.action, &instruction.source)?;
        let Action::InstallEffect {
            subjects,
            effect: definition,
            duration,
            ..
        } = &instruction.action
        else {
            return Err(unsupported("damage prevention subjects"));
        };
        let shape =
            projection(definition).ok_or_else(|| unsupported("damage prevention effect"))?;
        let (members, recipients, sources, present) = match subjects {
            InstallationSubjects::Objects { objects, affected } => {
                let members = execution.objects(self, objects)?;
                let captured = frozen(execution, self, &members)?;
                execution.slots.insert(
                    affected.key(),
                    Slot::Objects {
                        members: members.clone(),
                        on_field_at_capture: true,
                    },
                );
                let recipients = shape
                    .recipients
                    .as_ref()
                    .map(|_| Targets::Objects(captured.clone()));
                let sources = shape.damage_source.map(|_| captured);
                let present = !members.is_empty();
                (members, recipients, sources, present)
            }
            InstallationSubjects::Players { players, .. } => {
                let players = execution
                    .players(self, players)?
                    .into_iter()
                    .map(|player| Ok(format!("{}.leader", seat_name(player)?)))
                    .collect::<Result<Vec<_>>>()?;
                let present = !players.is_empty();
                (vec![], Some(Targets::Leaders(players)), None, present)
            }
        };
        if present {
            let end = EffectEnd::at(self, execution, &duration.end)?;
            let label = self.prevention_label(execution)?;
            let rewrite = match shape.rewrite {
                EventRewrite::PreventDamage { .. } => Rewrite::Prevent,
                EventRewrite::AddDamage {
                    amount: Expr::Literal(amount),
                } => Rewrite::Add(amount.0),
                EventRewrite::CapDamage {
                    threshold: Expr::Literal(threshold),
                    replacement: Expr::Literal(amount),
                } => Rewrite::Cap(threshold.0, amount.0),
                _ => return Err(unsupported("installed prevention rewrite")),
            };
            let interval = match duration.intervals.as_slice() {
                [] => None,
                [interval] => Some(TurnInterval::at(self, execution, interval)?),
                _ => return Err(unsupported("installed prevention intervals")),
            };
            let granted = match (subjects, rewrite) {
                (InstallationSubjects::Objects { .. }, Rewrite::Cap(..)) => {
                    Some(GrantOrigin::Installed {
                        provider: self.installed_effect_provider(execution)?,
                        execution: execution.id.0,
                        instruction: instruction.id.0,
                    })
                }
                _ => None,
            };
            let effect = self.state.next_ir_effect;
            self.state.next_ir_effect = effect
                .checked_add(1)
                .ok_or_else(|| crate::invalid("prevention identities exhausted"))?;
            let origin = EffectOrigin::capture(self, execution, &instruction.source)?;
            self.state.ir_preventions.push(PreventionState {
                origin,
                effect,
                execution: execution.id.0,
                recipients,
                sources,
                kind: shape.kind.into(),
                end,
                interval,
                main_live: true,
                remaining: shape.usage.map(|usage| usage.count.0),
                rewrite,
                label,
                granted,
            });
        }
        execution
            .receipts
            .insert(instruction.receipt, InstructionOutcome::Installed(members));
        Ok(())
    }

    /// Damage caps the holder currently has as gained abilities, for a suppression cutoff.
    pub(in crate::game::internal) fn internal_prevention_grants(
        &self,
        holder: &str,
    ) -> Result<Vec<GrantOrigin>> {
        let current = self.object(holder)?;
        Ok(self
            .state
            .ir_preventions
            .iter()
            .filter(|effect| {
                matches!(&effect.recipients, Some(Targets::Objects(objects))
                if objects.iter().any(|member| {
                    member.id == holder && member.generation == current.generation
                }))
            })
            .filter_map(|effect| effect.granted.clone())
            .collect())
    }

    fn prevention_label(&self, execution: &Execution) -> Result<Label> {
        if execution.ability.is_some() {
            let provider = self.installed_effect_provider(execution)?;
            let ordinal =
                self.printed_face_ordinal(&provider.card, &FaceId(provider.span.face.clone()))?;
            let name = self.catalog.rules_label(&provider.card, ordinal)?;
            return Ok(Label {
                card: provider.card,
                name,
                line: Some(u64::from(provider.span.line)),
            });
        }
        // Fragment producers have no printed ability proof; only retain an existing public face.
        let object = self
            .state
            .objects
            .get(&execution.context.source)
            .ok_or_else(|| unsupported("public prevention provider is unavailable"))?;
        let name = self.card_name(&object.id)?;
        Ok(Label {
            card: object.card.clone(),
            name,
            line: None,
        })
    }

    pub(in crate::game) fn internal_prevention_remaining(&self, effect: u64) -> Result<u64> {
        self.state
            .ir_preventions
            .iter()
            .find(|state| state.effect == effect)
            .and_then(|state| state.remaining)
            .ok_or_else(|| crate::invalid("missing limited damage prevention"))
    }

    pub(in crate::game) fn internal_prevention_set_remaining(
        &mut self,
        effect: u64,
        remaining: u64,
    ) -> Result<()> {
        let state = self
            .state
            .ir_preventions
            .iter_mut()
            .find(|state| state.effect == effect)
            .ok_or_else(|| crate::invalid("missing limited damage prevention"))?;
        state.remaining = Some(remaining);
        Ok(())
    }

    pub(in crate::game) fn internal_prevention_references(
        &self,
        hit: &Value,
        snapshot: Option<&SourceSnapshot>,
    ) -> Result<Vec<DamageReplacement>> {
        let target = hit["target"]
            .as_str()
            .ok_or_else(|| crate::invalid("damage target"))?;
        let source = hit["source"]
            .as_str()
            .ok_or_else(|| crate::invalid("damage source"))?;
        let generation = hit["source_generation"].as_u64();
        let mut references = Vec::new();
        for effect in &self.state.ir_preventions {
            if effect.remaining == Some(0)
                || !effect.active()
                || !effect.kind.matches(hit)
                || effect.end.source_expired(self)
            {
                continue;
            }
            let target_matches = match &effect.recipients {
                None => true,
                Some(Targets::Leaders(players)) => players.iter().any(|player| player == target),
                Some(Targets::Objects(objects)) => {
                    if target.ends_with(".leader") {
                        false
                    } else {
                        let current = self.object(target)?;
                        objects.iter().any(|member| {
                            member.id == target && current.generation == member.generation
                        }) && effect
                            .granted
                            .as_ref()
                            .is_none_or(|origin| !self.internal_suppresses_grant(target, origin))
                    }
                }
            };
            let source_matches = match &effect.sources {
                None => true,
                Some(objects) if objects.iter().any(|member| member.id == source) => {
                    let generation = generation
                        .ok_or_else(|| unsupported("damage source generation is unavailable"))?;
                    objects
                        .iter()
                        .any(|member| member.id == source && member.generation == generation)
                }
                Some(_) => false,
            };
            if target_matches && source_matches {
                let (delta, cap, prevent) = match effect.rewrite {
                    Rewrite::Prevent => (0, None, true),
                    Rewrite::Add(amount) => (amount, None, false),
                    Rewrite::Cap(threshold, amount) => (
                        0,
                        Some((
                            i64::try_from(threshold).unwrap_or_default(),
                            i64::try_from(amount).unwrap_or_default(),
                        )),
                        false,
                    ),
                };
                references.push(DamageReplacement {
                    reference: json!({"effect":effect.effect}),
                    label: effect.label.clone(),
                    delta,
                    multiply: None,
                    cap,
                    prevent,
                    redirect: None,
                    consumption: effect
                        .remaining
                        .filter(|remaining| *remaining > 0)
                        .map(|_| effect.effect),
                });
            }
        }
        self.static_prevention_references(hit, snapshot, &mut references)?;
        Ok(references)
    }

    fn prevention_providers(&self) -> impl Iterator<Item = String> + '_ {
        self.field_ids().into_iter().chain(
            self.state
                .objects
                .values()
                .filter(|object| object.zone == "equipment")
                .map(|object| object.id.clone()),
        )
    }

    fn static_damage_replacement(
        &self,
        provider: &str,
        generation: u64,
        located: &EffectiveAbility,
        id: u64,
        card: &str,
        rewrite: &EventRewrite,
    ) -> Result<DamageReplacement> {
        let mut label = Label {
            card: card.to_owned(),
            name: self.card_name(provider)?,
            line: Some(u64::from(located.source.line)),
        };
        let mut reference = json!({"source":provider, "generation":generation, "definition":id, "line":located.source.line});
        self.granted_prevention_label(located, &mut label, &mut reference)?;
        let (delta, multiply, cap, prevent) = match rewrite {
            EventRewrite::PreventDamage { .. } => (0, None, None, true),
            EventRewrite::DamageToHolder {} => (0, None, None, false),
            EventRewrite::AddDamage {
                amount: Expr::Literal(amount),
            } => (amount.0, None, None, false),
            EventRewrite::AddDamage { amount } => {
                (self.counter_delta(provider, amount)?, None, None, false)
            }
            EventRewrite::CapDamage {
                threshold: Expr::Literal(threshold),
                replacement: Expr::Literal(amount),
            } => (
                0,
                None,
                Some((
                    i64::try_from(threshold.0).unwrap_or_default(),
                    i64::try_from(amount.0).unwrap_or_default(),
                )),
                false,
            ),
            EventRewrite::MultiplyDamage { .. } => (
                0,
                Some(damage_multiplier(rewrite).ok_or_else(|| unsupported("damage multiplier"))?),
                None,
                false,
            ),
            _ => return Err(unsupported("damage rewrite arithmetic")),
        };
        Ok(DamageReplacement {
            reference,
            label,
            delta,
            multiply,
            cap,
            prevent,
            consumption: None,
            redirect: matches!(rewrite, EventRewrite::DamageToHolder {})
                .then(|| (provider.to_owned(), generation)),
        })
    }

    fn static_prevention_references(
        &self,
        hit: &Value,
        snapshot: Option<&SourceSnapshot>,
        references: &mut Vec<DamageReplacement>,
    ) -> Result<()> {
        let target = hit["target"]
            .as_str()
            .ok_or_else(|| crate::invalid("damage target"))?;
        let source = hit["source"]
            .as_str()
            .ok_or_else(|| crate::invalid("damage source"))?;
        for provider in self.prevention_providers() {
            let slot = self.locate(&provider)?;
            let zone = if self.object(slot)?.zone == "equipment" {
                ZoneKind::Equipment
            } else {
                ZoneKind::Field
            };
            let (card, _) = self.internal_effective_print(slot)?;
            if !self.is_printing_loaded(&card) && !self.internal_has_local_definitions(slot) {
                continue;
            }
            let abilities = self
                .internal_effective_abilities(slot)?
                .iter()
                .filter(|ability| {
                    ability.node.active_zones == [zone]
                        && static_declarations::contains(&ability.node, Family::Prevention)
                })
                .cloned()
                .collect::<Vec<_>>();
            if abilities.is_empty() {
                continue;
            }
            let object = self.object(&provider)?;
            let execution = self.provider_execution(&provider, None)?;
            for located in abilities {
                for effect in &located.node.declarations {
                    let Some(shape) = projection(effect) else {
                        if static_declarations::family(effect).is_some()
                            || holder_removal::projection(effect).is_some()
                        {
                            continue;
                        }
                        return Err(unsupported("static prevention declaration"));
                    };
                    if !Kind::from(shape.kind).matches(hit)
                        || !execution.boolean(self, shape.condition)?.0
                    {
                        continue;
                    }
                    let target_matches =
                        recipient_matches(shape.recipients.as_ref(), &execution, self, target)?;
                    if !target_matches {
                        continue;
                    }
                    if !damage_source_matches(
                        shape.damage_source,
                        &execution,
                        self,
                        source,
                        hit,
                        snapshot,
                    )? {
                        continue;
                    }
                    let Effect::Replacement { id, .. } = effect else {
                        return Err(unsupported("prevention definition"));
                    };
                    references.push(self.static_damage_replacement(
                        &provider,
                        object.generation,
                        &located,
                        id.0,
                        &card,
                        shape.rewrite,
                    )?);
                }
            }
        }
        Ok(())
    }

    /// 「これの…カウンター1個につき+N」 read from the provider when the damage is proposed.
    fn counter_delta(&self, provider: &str, amount: &Expr<Int>) -> Result<i64> {
        let (kind, step) =
            holder_counter_step(amount).ok_or_else(|| unsupported("damage rewrite arithmetic"))?;
        i64::try_from(self.card_counter(provider, kind)?.0)
            .map_err(crate::invalid)?
            .checked_mul(step)
            .ok_or_else(|| crate::invalid("damage modifier overflow"))
    }

    fn granted_prevention_label(
        &self,
        located: &EffectiveAbility,
        label: &mut Label,
        reference: &mut Value,
    ) -> Result<()> {
        if let Some(origin) = &located.grant {
            let text = origin.provider();
            let face = self.printed_face_ordinal(&text.card, &FaceId(text.span.face.clone()))?;
            label.card.clone_from(&text.card);
            label.name = self.catalog.rules_label(&label.card, face)?;
            reference["grant"] = origin.public_stamp();
        }
        Ok(())
    }

    pub(in crate::game) fn internal_preventions_end_turn(&mut self, turn: u64) {
        self.state.ir_preventions.retain_mut(|effect| {
            if let Some(interval) = effect.interval.as_mut() {
                interval.finish(turn);
            }
            if effect.end == EffectEnd::Turn(turn) {
                effect.main_live = false;
            }
            effect.main_live || effect.interval.is_some_and(TurnInterval::pending)
        });
    }
    pub(in crate::game::internal) fn internal_preventions_end_resolution(
        &mut self,
        execution: ExecutionId,
    ) {
        let ends = |effect: &PreventionState| {
            effect.end == EffectEnd::EndResolution && effect.execution == execution.0
        };
        if self.state.ir_preventions.iter().any(ends) {
            self.state.ir_preventions.retain(|effect| !ends(effect));
        }
    }
    pub(in crate::game) fn internal_preventions_begin_turn(&mut self) -> Result<()> {
        let turn = self.state.schedule.current()?;
        let player = player_id(self.active())?.seat;
        for effect in &mut self.state.ir_preventions {
            effect.end.begin(turn, player);
            if let Some(interval) = effect.interval.as_mut() {
                interval.begin(turn, player);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;

pub(in crate::game::internal) fn requirement(
    requirements: &Requirements,
    requirement: &Requirement,
) -> bool {
    if !matches!(
        requirement.capability.code,
        "shape.Effect.Replacement"
            | "effect.replacement"
            | "shape.ProposedEventPattern.Damage"
            | "shape.Predicate.RecipientIsFollower"
            | "predicate.recipient-follower"
            | "shape.Predicate.RecipientIsLeader"
            | "predicate.recipient-leader"
            | "shape.Predicate.MemberOf"
            | "predicate.member-of"
            | "shape.DamageRecipient.Bound"
            | "shape.EventRewrite.PreventDamage"
            | "replacement.damage.prevent"
            | "shape.EventRewrite.AddDamage"
            | "replacement.damage.add"
            | "shape.EventRewrite.CapDamage"
            | "replacement.damage.cap"
            | "shape.UseLimit"
            | "shape.UsageScope.SharedPlayer"
            | "usage.shared-player"
            | "shape.EffectReference.CurrentInstallation"
            | "internal.ReplacementScope.General"
            | "internal.OncePerEvent.Enforced"
            | "internal.DamageKind.Any"
            | "internal.DamageKind.Combat"
            | "internal.DamageKind.Ability"
            | "shape.PlayerRef.ProposedDamageRecipient"
            | "shape.PlayerRef.ProposedDamageController"
            | "player.proposed-damage-controller"
            | "player.proposed-damage-recipient"
    ) {
        return false;
    }
    let roots = requirements
        .required
        .iter()
        .filter(|item| item.capability.code == "shape.Effect.Replacement")
        .flat_map(|item| &item.locations)
        .filter(|location| location.ir_path.ends_with("/instruction/action/effect"))
        .collect::<Vec<_>>();
    // Pattern wrappers have a closed consumer; ordinary boolean expressions do not.
    requirement.locations.iter().all(|location| {
        roots.iter().any(|root| {
            location
                .ir_path
                .strip_prefix(root.ir_path.as_str())
                .is_some_and(|suffix| suffix.is_empty() || suffix.starts_with('/'))
        })
    })
}

pub(in crate::game::internal) fn mask_pattern(
    action: &mut Action,
    origin: &AbilitySource,
) -> Result<()> {
    if !matches!(&*action, Action::InstallEffect { effect, .. } if projection(effect).is_some()) {
        return Ok(());
    }
    check_install(action, origin)?;
    let Action::InstallEffect { effect, .. } = action else {
        return Err(unsupported("prevention instruction"));
    };
    let Effect::Replacement {
        pattern: ProposedEventPattern::Damage {
            recipient, source, ..
        },
        ..
    } = effect.as_mut()
    else {
        return Err(unsupported("prevention pattern"));
    };
    // Only validated event wrappers are masked; duration and instruction reads remain visible.
    if let Some(filter) = recipient {
        filter.condition = Expr::Literal(Bool(true));
    }
    if let Some(filter) = source {
        filter.condition = Expr::Literal(Bool(true));
    }
    Ok(())
}

impl Game {
    pub(in crate::game::internal) fn player_replacement_origin(
        &self,
        reference: &Value,
    ) -> Result<Option<EffectOrigin>> {
        if let Some(id) = reference["effect"].as_u64() {
            return Ok(self
                .state
                .ir_preventions
                .iter()
                .find(|effect| effect.effect == id)
                .map(|effect| effect.origin.clone()));
        }
        let holder = reference["source"]
            .as_str()
            .ok_or_else(|| crate::invalid("replacement holder"))?;
        if reference["generation"].as_u64() != Some(self.object(holder)?.generation) {
            return Err(crate::invalid("replacement generation"));
        }
        let definition = reference["definition"]
            .as_u64()
            .ok_or_else(|| crate::invalid("replacement definition"))?;
        let effective = self.internal_effective_abilities(holder)?;
        let mut matches = effective.iter().filter(|ability| {
            ability
                .grant
                .as_ref()
                .map_or(Value::Null, GrantOrigin::public_stamp)
                == reference["grant"]
                && ability.node.declarations.iter().any(|effect| {
                    matches!(effect,
                    Effect::Replacement {id,..} if id.0 == definition)
                })
        });
        let ability = matches
            .next()
            .ok_or_else(|| crate::invalid("replacement text origin"))?;
        // Ambiguous evidence must not silently select an unrelated text provider.
        if matches.next().is_some() {
            return Err(crate::invalid("ambiguous replacement text origin"));
        }
        self.activation_text_origin(holder, ability).map(Some)
    }

    pub(in crate::game::internal) fn player_replacement_link(
        &self,
        reference: &Value,
    ) -> Option<ObjectLink> {
        if let Some(id) = reference["effect"].as_u64() {
            return self
                .state
                .ir_preventions
                .iter()
                .find(|effect| effect.effect == id)
                .map(|effect| effect.origin.holder_link());
        }
        Some(ObjectLink::capture(
            self,
            reference["source"].as_str()?,
            reference["generation"].as_u64()?,
        ))
    }
}
