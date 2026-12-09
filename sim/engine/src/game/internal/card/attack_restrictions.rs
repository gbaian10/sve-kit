use super::super::duration::{TurnInterval, TurnWindow};
use super::super::observation::EffectOrigin;
use super::super::{Execution, InstructionOutcome, Slot};
use crate::game::object_state::ObjectNumber;
use crate::game::object_table::ObjectSlot;
use crate::game::other;
use crate::game::player::Viewer;
use crate::game::player::observation::InstalledEffect;
use crate::ir::PlayerId;
use crate::ir::{
    Bool, DurationEnd, InstallationSubjects, InstallationTime, Interval, Selector, TimeAnchor,
};
use core::iter::once;
use serde::{Deserialize, Serialize};

use super::super::{Context, ObjectIdentities, admission, invalid, player_id};
use super::{Ability, Game, Located, Result, unsupported};
use crate::ir::attack_restrictions::{self, AttackPermission, projection, ward_projection};
use crate::ir::{
    AbilityQualification, Action, BatchPolicy, Control, DamageAmount, DamageFlags, DamageRecipient,
    Effect, EffectDefinitionId, Expr, Generation, Instruction, InstructionContext, InstructionId,
    Int, Node, ObjectOperand, ObjectRef, ObjectView, PlayerRef, Program, ReceiptId, RecipientSet,
    RuntimeDamageRecipient, ZoneKind,
};

pub(super) fn is_static(ability: &Ability) -> bool {
    attack_restrictions::is_static(ability)
        || attack_restrictions::is_ward_static(ability)
        || attack_restrictions::is_required_static(ability)
}

pub(super) fn check(located: &Located<Ability>) -> Result<()> {
    let ability = &located.node;
    if !is_static(ability)
        || ability.active_zones != [ZoneKind::Field]
        || ability.qualification != AbilityQualification::Ordinary
        || ability.source.holder != (ObjectOperand::SourceHolder {})
        || ability.source.controller != (PlayerRef::Controller {})
        || ability.play.is_some()
        || ability.trigger.is_some()
        || ability.body.is_some()
        || !ability.event_captures.is_empty()
    {
        return Err(unsupported("static attack permission header"));
    }
    for effect in &ability.declarations {
        let shape = projection(effect)
            .or_else(|| ward_projection(effect))
            .or_else(|| attack_restrictions::require_projection(effect))
            .ok_or_else(|| unsupported("attack permission shape"))?;
        let mut sets = vec![RecipientSet::Objects {
            objects: shape.attacker.clone(),
        }];
        if let Some(target) = shape.target {
            if attack_restrictions::is_owner_field(target) {
                if shape.query.is_some()
                    || *shape.condition != Expr::Literal(Bool(true))
                    || *shape.attacker
                        != (Selector::Objects {
                            objects: vec![ObjectOperand::SourceHolder {}],
                        })
                {
                    return Err(unsupported("source owner's field attack restriction"));
                }
            } else {
                sets.push(target.clone());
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
                        condition: if attack_restrictions::is_required_static(ability) {
                            super::super::source::mask_holder_posture(shape.condition)
                        } else {
                            shape.condition.clone()
                        },
                        then_body: body,
                        else_body: None,
                    },
                },
            }],
        };
        // Reuse selector and predicate admission without executing the zero-damage probe.
        admission::check_card(&program, &located.source, &ability.source, None)?;
    }
    Ok(())
}

impl Game {
    pub(in crate::game::internal) fn observed_attack_locks(
        &self,
        perspective: Viewer,
        slot: ObjectSlot,
    ) -> Result<Vec<InstalledEffect>> {
        use crate::game::player::observation::{InstalledChange, InstalledEffect, viewer};
        let holder = self.slot_id(slot)?;
        let object = self.object(slot)?;
        self.state
            .ir_attack_restrictions
            .iter()
            .filter(|lock| {
                object.zone == "field" && lock.id == holder && lock.generation == object.generation
            })
            .map(|lock| {
                let leaders = lock
                    .leaders
                    .as_ref()
                    .map(|players| {
                        players
                            .iter()
                            .map(|seat| viewer(super::seat_name(PlayerId { seat: *seat })?))
                            .collect::<Result<Vec<_>>>()
                    })
                    .transpose()?;
                let live = !lock.window.end.source_expired(self);
                Ok(InstalledEffect {
                    source: lock.origin.observed(self, perspective),
                    expires: lock.window.end.observed()?,
                    main_live: live && !lock.window.main_ended,
                    intervals: lock
                        .window
                        .interval
                        .map(TurnInterval::observed)
                        .transpose()?
                        .flatten()
                        .into_iter()
                        .collect(),
                    active: live && lock.window.active(),
                    change: InstalledChange::AttackRestriction { leaders },
                })
            })
            .collect()
    }

    pub(in crate::game) fn internal_attack_required(&self) -> Result<bool> {
        let opponent = other(self.active());
        let leader = format!("{opponent}.leader");
        for provider in self.field_slots() {
            let provider = provider?;
            if !self.effective_printing_loaded(provider)? {
                continue;
            }
            let abilities = self
                .internal_effective_abilities(provider)?
                .iter()
                .filter(|ability| attack_restrictions::is_required_static(&ability.node))
                .cloned()
                .collect::<Vec<_>>();
            if abilities.is_empty() {
                continue;
            }
            let object = self.object(provider)?;
            let ids = ObjectIdentities::Ordered(self.state.objects.order());
            let execution = self.card_execution(
                Context {
                    source: self.slot_id(provider)?.to_owned(),
                    generation: Generation(object.generation),
                    controller: player_id(&object.controller)?,
                },
                ids,
            );
            for ability in abilities {
                for effect in &ability.node.declarations {
                    let shape = attack_restrictions::require_projection(effect)
                        .ok_or_else(|| invalid("attack requirement"))?;
                    if !execution.boolean(self, shape.condition)?.0 {
                        continue;
                    }
                    for reference in execution.objects(self, shape.attacker)? {
                        let id = execution.object_id(reference)?;
                        let attacker = self.object(id)?;
                        if attacker.zone != "field"
                            || attacker.generation != reference.generation.0
                            || attacker.controller != self.active()
                            || attacker.state.number_or_zero(ObjectNumber::AttacksThisTurn) >= 1
                        {
                            continue;
                        }
                        let Some(mut check) = self.attack_check(id)? else {
                            continue;
                        };
                        for target in self
                            .zone_ids(opponent, "field")
                            .chain(once(leader.as_str()))
                        {
                            if check.allows(target, None)? {
                                return Ok(true);
                            }
                        }
                    }
                }
            }
        }
        Ok(false)
    }

    pub(in crate::game) fn internal_attack_restricted(
        &self,
        attacker: &str,
        target: &str,
        ignored: Option<(&str, EffectDefinitionId)>,
    ) -> Result<bool> {
        if self.installed_attack_restricted(attacker, target)? {
            return Ok(true);
        }
        self.printed_attack_permission(attacker, Some(target), projection, ignored)
    }

    pub(in crate::game) fn internal_ignores_ward(&self, attacker: &str) -> Result<bool> {
        self.printed_attack_permission(attacker, None, ward_projection, None)
    }

    fn printed_attack_permission(
        &self,
        attacker: &str,
        target: Option<&str>,
        project: fn(&Effect) -> Option<AttackPermission<'_>>,
        ignored: Option<(&str, EffectDefinitionId)>,
    ) -> Result<bool> {
        for provider in self.field_slots() {
            let provider = provider?;
            if !self.effective_printing_loaded(provider)? {
                continue;
            }
            let abilities = self
                .internal_printed_abilities(provider)?
                .iter()
                .filter(|ability| is_static(&ability.node))
                .cloned()
                .collect::<Vec<_>>();
            if abilities.is_empty() {
                continue;
            }
            let object = self.object(provider)?;
            let ids = ObjectIdentities::Ordered(self.state.objects.order());
            let execution = self.card_execution(
                Context {
                    source: self.slot_id(provider)?.to_owned(),
                    generation: Generation(object.generation),
                    controller: player_id(&object.controller)?,
                },
                ids,
            );
            let attacker = execution.reference(self, attacker)?;
            let recipient = if let Some(target) = target {
                Some(if let Some(seat) = target.strip_suffix(".leader") {
                    RuntimeDamageRecipient::Leader {
                        player: player_id(seat)?,
                    }
                } else {
                    RuntimeDamageRecipient::Object {
                        object: execution.reference(self, target)?,
                    }
                })
            } else {
                None
            };
            for ability in abilities {
                for effect in &ability.node.declarations {
                    let Some(shape) = project(effect) else {
                        continue;
                    };
                    if shape.query.is_some_and(|clause| {
                        ignored == Some((execution.context.source.as_str(), clause))
                    }) {
                        continue;
                    }
                    if let Some(allowed_targets) = shape.target {
                        let Some(recipient) = recipient.as_ref() else {
                            continue;
                        };
                        if !execution
                            .recipients(self, allowed_targets)?
                            .members()
                            .contains(recipient)
                        {
                            continue;
                        }
                    }
                    if !execution.boolean(self, shape.condition)?.0
                        || !execution.objects(self, shape.attacker)?.contains(&attacker)
                    {
                        continue;
                    }
                    if let Some(clause) = shape.query
                        && !self.has_follower_attack(&execution, attacker, clause)?
                    {
                        continue;
                    }
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn has_follower_attack(
        &self,
        execution: &Execution,
        attacker: ObjectRef,
        clause: EffectDefinitionId,
    ) -> Result<bool> {
        let id = execution.object_id(attacker)?;
        let controller = &self.object(id)?.controller;
        for target in self.zone_ids(other(controller), "field") {
            if self.can_attack_ignoring(id, target, Some((&execution.context.source, clause)))? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(in crate::game) struct AttackLock {
    origin: EffectOrigin,
    id: String,
    generation: u64,
    leaders: Option<Vec<u32>>,
    #[serde(flatten)]
    window: TurnWindow,
}

pub(in crate::game::internal) fn check_install(action: &Action) -> Result<()> {
    let Action::InstallEffect {
        subjects: InstallationSubjects::Objects { affected, .. },
        capture: InstallationTime::InstructionStart,
        effect,
        duration,
    } = action
    else {
        return Err(unsupported("attack permission installation"));
    };
    let shape = projection(effect).ok_or_else(|| unsupported("installed attack permission"))?;
    let valid_interval = match duration.intervals.as_slice() {
        [] => true,
        [Interval::DuringNextTurn { player }] => {
            duration.end == (DurationEnd::CurrentTurnEnd {})
                || matches!(&duration.end, DurationEnd::NextTurnEnd { player: end } if player == end)
        }
        _ => false,
    };
    if shape.query.is_some()
        || !valid_interval
        || *shape.attacker
            != (Selector::Bound {
                reference: *affected,
            })
        || shape.duration != duration
        || *shape.condition != Expr::Literal(Bool(true))
        || duration.anchor != (TimeAnchor::Installation {})
        || duration.usage.is_some()
        || !matches!(
            duration.end,
            DurationEnd::CurrentTurnEnd {}
                | DurationEnd::NextTurnEnd { .. }
                | DurationEnd::NoTemporalExpiry {}
        )
        || duration.intervals.len() > 1
        || duration
            .intervals
            .iter()
            .any(|interval| !matches!(interval, Interval::DuringNextTurn { .. }))
        || shape.target.is_some_and(|target| match target {
            RecipientSet::Leaders { .. } => false,
            RecipientSet::Explicit { recipients } => recipients
                .iter()
                .any(|recipient| !matches!(recipient, DamageRecipient::Leader { .. })),
            _ => true,
        })
    {
        return Err(unsupported("attack permission capture, target or lifetime"));
    }
    Ok(())
}

impl Game {
    pub(in crate::game::internal) fn internal_install_attack_restriction(
        &mut self,
        execution: &mut Execution,
        instruction: &Instruction,
    ) -> Result<()> {
        check_install(&instruction.action)?;
        let Action::InstallEffect {
            subjects: InstallationSubjects::Objects { objects, affected },
            effect,
            duration,
            ..
        } = &instruction.action
        else {
            return Err(unsupported("attack permission subjects"));
        };
        let shape = projection(effect).ok_or_else(|| unsupported("attack permission"))?;
        let leaders = shape
            .target
            .map(|target| {
                execution.recipients(self, target).map(|recipients| {
                    recipients
                        .members()
                        .iter()
                        .map(|recipient| match recipient {
                            RuntimeDamageRecipient::Leader { player } => Ok(player.seat),
                            RuntimeDamageRecipient::Object { .. } => {
                                Err(unsupported("installed attack target"))
                            }
                        })
                        .collect::<Result<Vec<_>>>()
                })
            })
            .transpose()?
            .transpose()?;
        let members = execution.objects(self, objects)?;
        execution.slots.insert(
            affected.key(),
            Slot::Objects {
                members: members.clone(),
                on_field_at_capture: true,
            },
        );
        let window = TurnWindow::at(self, execution, duration)?;
        let mut installed = Vec::new();
        for member in members {
            let id = execution.object_id(member)?.to_owned();
            let object = self.object(&id)?;
            if object.zone != "field" || object.generation != member.generation.0 {
                continue;
            }
            let origin = EffectOrigin::capture(self, execution, &instruction.source)?;
            self.state.ir_attack_restrictions.push(AttackLock {
                origin,
                id,
                generation: member.generation.0,
                leaders: leaders.clone(),
                window,
            });
            installed.push(member);
        }
        execution.receipts.insert(
            instruction.receipt,
            InstructionOutcome::Installed(installed),
        );
        Ok(())
    }

    fn installed_attack_restricted(&self, attacker: &str, target: &str) -> Result<bool> {
        let object = self.object(attacker)?;
        let leader = target
            .strip_suffix(".leader")
            .map(player_id)
            .transpose()?
            .map(|player| player.seat);
        Ok(self.state.ir_attack_restrictions.iter().any(|lock| {
            lock.id == attacker
                && lock.generation == object.generation
                && object.zone == "field"
                && lock.window.active()
                && !lock.window.end.source_expired(self)
                && lock
                    .leaders
                    .as_ref()
                    .is_none_or(|leaders| leader.is_some_and(|leader| leaders.contains(&leader)))
        }))
    }

    pub(in crate::game) fn internal_attack_restrictions_end_turn(&mut self, turn: u64) {
        self.state
            .ir_attack_restrictions
            .retain_mut(|lock| lock.window.retain_after(turn));
    }
    pub(in crate::game) fn internal_attack_restrictions_begin_turn(&mut self) -> Result<()> {
        let turn = self.state.schedule.current()?;
        let player = player_id(self.active())?.seat;
        for lock in &mut self.state.ir_attack_restrictions {
            lock.window.begin(turn, player);
        }
        Ok(())
    }
}
