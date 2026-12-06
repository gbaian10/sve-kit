use super::Game;
use crate::Result;
use crate::game::EventCause;
use crate::ir::SnapshotId;

impl Game {
    pub(super) fn life_change_triggers(
        &mut self,
        changes: &[(String, i64, i64)],
        cause: &EventCause,
        battle: bool,
        snapshot: SnapshotId,
    ) -> Result<()> {
        if changes.iter().any(|(_, before, after)| before != after) {
            self.require_ability_sources("event leader_life_change subscriptions")?;
        }
        self.internal_life_change_events(changes, cause, battle, snapshot)?;
        self.group();
        Ok(())
    }

    pub(super) fn change_life(&mut self, seat: &str, life: i64) -> Result<()> {
        let previous = self.player(seat)?.leader.life().unwrap_or_default();
        self.player_mut(seat)?.leader.set_life(life);
        self.internal_record_life_history(seat, previous, life);
        Ok(())
    }
}
