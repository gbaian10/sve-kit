use crate::game::object_state::{Flag, ObjectNumber};

use super::{Game, Object};
use crate::Result;

impl Game {
    pub(super) fn record_evolution_stat_change(&mut self, previous: &Object) -> Result<()> {
        for field in [ObjectNumber::Power, ObjectNumber::Hp] {
            let old = previous.state.number_or_zero(field);
            let new = self.object(&previous.id)?.state.number_or_zero(field);
            if old == new {
                continue;
            }
            if new > old {
                self.object_mut(&previous.id)?
                    .state
                    .set_flag(Flag::StatsIncreasedThisTurn, true);
            }
            let direction = if new > old { "increase" } else { "decrease" };
            self.require_ability_sources(format_args!(
                "event {}_{direction} subscriptions",
                field.key()
            ))?;
        }
        Ok(())
    }
}
