use super::{Game, Result};
use crate::game::turn_state::TurnPhase;
use crate::ir::{PlayerRelation, draw_restrictions};

impl Game {
    pub(in crate::game) fn internal_draw_forbidden(&self, seat: &str) -> Result<bool> {
        if self.state.turn.phase() == Some(TurnPhase::Start) {
            return Ok(false);
        }
        for provider in self.field_slots() {
            let provider = provider?;
            if !self.effective_printing_loaded(provider)? {
                continue;
            }
            let own = self.object(provider)?.controller == seat;
            for ability in &self.internal_effective_abilities(provider)? {
                if let Some(relation) = draw_restrictions::projection(&ability.node)
                    && own == (*relation == PlayerRelation::SelfPlayer)
                {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}
