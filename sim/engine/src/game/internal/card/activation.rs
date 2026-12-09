//! Activation eligibility is shared without allocating authority instances.

use super::super::grant::EffectiveAbility;
use super::super::unsupported;
use super::{Context, Game, player_id, seat_name};
use super::{activation_type, printed_origin, quick_activation_type, resource_entry};
use crate::game::object_state::Flag;
use crate::ir::quick::{is_printed_quick, printed_activation};
use crate::ir::{AbilityInstanceId, AbilityKind, Generation, PlayerId, TurnId, ZoneKind};
use crate::ir::{
    Action, CostSpec, Expr, Int, ObjectOperand, PlayerRef, Posture, Resource, ResourceOperation,
    Selector,
};
use crate::{Result, invalid};

impl Game {
    pub(in crate::game::internal) fn check_internal_activation(
        &self,
        holder: &str,
        ability: &EffectiveAbility,
        actor: PlayerId,
        instance: Option<AbilityInstanceId>,
    ) -> Result<Context> {
        let object = self.object(holder)?;
        self.internal_require_ability_permission(holder, &ability.node)?;
        if !self.activation_holder_available(holder, ability, actor)? {
            return Err(unsupported("activation holder, controller or timing"));
        }
        if ability.grant.is_none() {
            let (face, _) = printed_origin(&ability.node.source.origin)?;
            let (card, ordinal) = self.internal_effective_print(holder)?;
            if self.printed_face_ordinal(&card, face)? != ordinal {
                return Err(invalid("printed ability belongs to another face"));
            }
        }
        let context = Context {
            source: holder.into(),
            generation: Generation(object.generation),
            controller: player_id(&object.controller)?,
        };
        self.internal_context(&context)?;
        self.check_internal_resources()?;
        if resource_entry::intrinsic(&ability.node) {
            self.check_resource_entry_available(holder, &ability.node)?;
        }
        if let Some(instance) = instance
            && let Some(limit) = ability.node.play.as_ref().and_then(|play| play.limit)
            && !self.card_runtime.quota_available(
                instance,
                TurnId(self.state.schedule.current()?),
                limit,
            )
        {
            return Err(crate::EngineFailure::IllegalPlay(
                "activated ability quota exhausted".into(),
            ));
        }
        Ok(context)
    }
    pub(super) fn activation_holder_available(
        &self,
        holder: &str,
        ability: &EffectiveAbility,
        actor: PlayerId,
    ) -> Result<bool> {
        let object = self.object(holder)?;
        let seat = seat_name(actor)?;
        Ok(!(ability.node.kind != AbilityKind::Activated
            || !matches!(
                (object.zone.as_str(), ability.node.active_zones.as_slice()),
                ("field", [ZoneKind::Field])
                    | ("ex", [ZoneKind::Ex])
                    | ("hand", [ZoneKind::Hand])
                    | ("cemetery", [ZoneKind::Cemetery])
            )
            || object.controller != seat
            || !self.internal_play_timing(actor, is_printed_quick(&ability.node))
            // Installed grants follow initial ability loss; equipment grants are filtered upstream.
            || (object.state.is(Flag::Silenced) && ability.grant.is_none())
            || !activation_type(self.object_type(holder)?, &ability.node.active_zones)
            || (is_printed_quick(&ability.node)
                && !quick_activation_type(self.object_type(holder)?, &ability.node.active_zones))
            || !self.prepared.is_empty()))
    }
}

impl Game {
    /// Whether the menu can skip the probe: a leading fixed PP or self-act cost already fails,
    /// and nothing before the payment changes PP or posture. `false` leaves it to the probe.
    pub(super) fn activation_cost_unpayable(
        &self,
        holder: &str,
        ability: &EffectiveAbility,
        actor: PlayerId,
    ) -> Result<bool> {
        let node = &ability.definition.node;
        let Some(CostSpec::Ordered { steps }) = node.play.as_ref().map(|play| &play.costs) else {
            return Ok(false);
        };
        // The probe's new execution advances the epoch and play clock; they must not overflow.
        if resource_entry::intrinsic(node)
            || self.state.ir_epoch.value() == u64::MAX
            || self.state.ir_play_clock.value() == u64::MAX
        {
            return Ok(false);
        }
        let current = self
            .player(seat_name(actor)?)?
            .pp
            .current()
            .unwrap_or_default();
        let mut paid = 0_i64;
        // `Some(true)`: the PP runs short; `Some(false)`: the source is already acted.
        let mut failure = None;
        for step in steps {
            match &step.instruction.action {
                Action::Resource {
                    player: PlayerRef::Controller {},
                    resource: Resource::PpCurrent,
                    operation: ResourceOperation::Pay,
                    amount: Expr::Literal(Int(amount)),
                } if *amount >= 0 => {
                    paid = paid.saturating_add(*amount);
                    if paid > current {
                        failure = Some(true);
                        break;
                    }
                }
                Action::Posture {
                    objects: Selector::Objects { objects },
                    posture: Posture::Acted,
                } if objects.as_slice() == [ObjectOperand::SourceHolder {}] => {
                    if self.object(holder)?.state.flag(Flag::Acted) == Some(true) {
                        failure = Some(false);
                        break;
                    }
                }
                _ => return Ok(false),
            }
        }
        let Some(short) = failure else {
            return Ok(false);
        };
        if short && printed_activation(node) && !self.quick_activation_reductions_absent()? {
            return Ok(false);
        }
        // The probe checks these first and reports their failure, not the payment's.
        match self.check_internal_activation(holder, ability, actor, None) {
            Ok(_) | Err(crate::EngineFailure::IllegalPlay(_)) => {}
            Err(error) => return Err(error),
        }
        Ok(true)
    }
}
