use super::super::{Context, Execution, Naming, ObjectIdentities, player_id};
use super::{ExecutionId, Game, Result};
use crate::ir::Generation;

impl Execution {
    /// The execution that "this execution" names. A provider has always borrowed the id the IR
    /// epoch held when it read, so it still reads the epoch here.
    pub(in crate::game::internal) fn current_execution(&self, game: &Game) -> ExecutionId {
        match self.naming {
            Naming::Own => self.id,
            Naming::Epoch => ExecutionId(game.state.ir_epoch.value()),
        }
    }
}

impl Game {
    pub(in crate::game::internal) fn provider_execution(
        &self,
        source: &str,
        caller: Option<&Execution>,
    ) -> Result<Execution> {
        let object = self.object(source)?;
        // Payment selectors must use the caller's identities, without inheriting its private slots.
        let ids = caller.map_or_else(
            || ObjectIdentities::Ordered(self.state.objects.order()),
            |execution| execution.ids.clone(),
        );
        // Provider reads cannot recursively capture play counts or inherit private caller slots.
        // Well-formedness excludes AtPlay and AtResolution reads from provider conditions.
        // The id and play time stay unread here: a provider installs nothing, so nothing stamps
        // its play time, and history reads ask `current_execution`, which reads the epoch only
        // when it is needed. A fact that never needs it stays valid across new numbers.
        let mut execution = self.named_card_execution(
            Context {
                source: source.into(),
                generation: Generation(object.generation),
                controller: player_id(&object.controller)?,
            },
            ids,
            Some(&object.zone),
            ExecutionId(0),
            0,
        );
        execution.naming = Naming::Epoch;
        Ok(execution)
    }
}
