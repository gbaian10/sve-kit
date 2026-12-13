use super::{Game, Seat};
use crate::Result;

impl Game {
    pub(super) fn restricted(&self, id: &str, action: &str) -> Result<bool> {
        if id
            .strip_suffix(".leader")
            .is_some_and(|seat| self.internal_phase_restricted(seat, action))
        {
            return Ok(true);
        }
        if let Some(seat) = id.strip_suffix(".leader")
            && action == "draw"
            && self.internal_draw_forbidden(seat)?
        {
            return Ok(true);
        }
        if let Some(seat) = id.strip_suffix(".leader")
            && matches!(action, "win" | "lose")
            && let [true] = self.internal_results_forbidden([seat], action == "win", [false])?
        {
            return Ok(true);
        }
        if (action == "ignore_guard" && self.internal_ignores_ward(id)?)
            || self.internal_removal_restricted(id, action)?
        {
            return Ok(true);
        }
        self.require_ability_sources(format_args!("restriction {action}"))?;
        Ok(false)
    }

    pub(super) fn loss_restrictions(&self) -> Result<[bool; Seat::ALL.len()]> {
        let seats = Seat::ALL.map(Seat::name);
        let phase = seats.map(|seat| self.internal_phase_restricted(seat, "lose"));
        let forbidden = self.internal_results_forbidden(seats, false, phase)?;
        // Every unprotected seat requires the same source validation in this state.
        if forbidden.contains(&false) {
            self.require_ability_sources(format_args!("restriction lose"))?;
        }
        Ok(forbidden)
    }
}
