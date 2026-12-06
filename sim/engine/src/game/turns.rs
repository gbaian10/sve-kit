use crate::game::rule_event::{EventCause, RuleEvent};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Game, Seat};
use crate::{EngineFailure, Result, invalid};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TurnDirective {
    player: Seat,
    count: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct TurnSchedule {
    extra: Vec<TurnDirective>,
    skipped: Vec<TurnDirective>,
    normal: Option<Seat>,
    /// Only turns which actually begin receive an identity, including extra turns.
    current: u64,
    closed: bool,
}

impl TurnSchedule {
    pub(super) fn current(&self) -> Result<u64> {
        if self.closed {
            return Err(invalid("current turn cleanup has already occurred"));
        }
        Ok(self.current)
    }

    pub(super) fn close(&mut self) -> Result<u64> {
        let current = self.current()?;
        self.closed = true;
        Ok(current)
    }

    pub(super) fn begin(&mut self) -> Result<()> {
        self.current = self
            .current
            .checked_add(1)
            .ok_or_else(|| invalid("turn identities exhausted"))?;
        self.closed = false;
        Ok(())
    }

    pub(super) fn load(value: &Value) -> Result<Self> {
        let schedule: Self = if value.is_null() {
            Self::default()
        } else {
            serde_json::from_value(value.clone()).map_err(invalid)?
        };
        if schedule
            .extra
            .iter()
            .chain(&schedule.skipped)
            .any(|directive| directive.count == 0)
        {
            return Err(invalid("turn directives require a positive count"));
        }
        schedule.check_size()?;
        Ok(schedule)
    }

    fn check_size(&self) -> Result<()> {
        let count = self
            .extra
            .iter()
            .chain(&self.skipped)
            .fold(0_u64, |total, directive| {
                total.saturating_add(u64::from(directive.count))
            });
        if count > 10_000 {
            return Err(EngineFailure::Unsupported(
                "turn schedule exceeds prototype limit".into(),
            ));
        }
        Ok(())
    }

    fn pop_extra(&mut self) -> Option<Seat> {
        let directive = self.extra.last_mut()?;
        let player = directive.player;
        directive.count = directive.count.saturating_sub(1);
        if directive.count == 0 {
            self.extra.pop();
        }
        Some(player)
    }

    fn consume_skip(&mut self, player: Seat) -> bool {
        let Some(index) = self
            .skipped
            .iter()
            .rposition(|directive| directive.player == player)
        else {
            return false;
        };
        let Some(directive) = self.skipped.get_mut(index) else {
            return false;
        };
        directive.count = directive.count.saturating_sub(1);
        if directive.count == 0 {
            self.skipped.remove(index);
        }
        true
    }
}

impl Game {
    pub(super) fn insert_extra_turns(&mut self, player: Seat, count: u32) -> Result<()> {
        self.state
            .schedule
            .extra
            .push(TurnDirective { player, count });
        self.state.schedule.check_size()
    }

    pub(super) fn skip_next_turn(&mut self, player: Seat) -> Result<()> {
        self.state
            .schedule
            .skipped
            .push(TurnDirective { player, count: 1 });
        self.state.schedule.check_size()
    }

    pub(super) fn next_scheduled_player(&mut self) -> Result<Seat> {
        self.state.schedule.check_size()?;
        let mut normal = self
            .state
            .schedule
            .normal
            .take()
            .unwrap_or_else(|| self.state.turn.active().map_or(Seat::P1, Seat::opponent));
        loop {
            let extra = self.state.schedule.pop_extra();
            let candidate = extra.unwrap_or(normal);
            if extra.is_none() {
                normal = candidate.opponent();
            }
            if self.state.schedule.consume_skip(candidate) {
                let group = self.group();
                self.emit(
                    &RuleEvent::SkipTurn {
                        player: candidate.name(),
                        extra: extra.is_some(),
                    },
                    &EventCause::rule("5.26.2"),
                    group,
                );
            } else {
                self.state.schedule.normal = extra.map(|_| normal);
                return Ok(candidate);
            }
        }
    }
}
