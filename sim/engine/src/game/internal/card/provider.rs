use super::super::{Context, Execution, Naming, ObjectIdentities, player_id};
use super::{ExecutionId, Game, Result};
use crate::game::object_table::Locate;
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
        source: impl Locate,
        caller: Option<&Execution>,
    ) -> Result<Execution> {
        let source = self.locate(source)?;
        let object = self.object(source)?;
        // Payment selectors must use the caller's identities, without inheriting its private slots.
        let ids = caller.map_or_else(
            || ObjectIdentities::Ordered(self.state.objects.order()),
            |execution| execution.ids.clone(),
        );
        // A provider installs nothing. Read the epoch only when a history query needs it so
        // declarations that do not depend on numbering can reuse cached facts.
        let mut execution = self.named_card_execution(
            Context {
                // The table key, as callers named it; a restored object's embedded ID can differ.
                source: self.slot_id(source)?.into(),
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
