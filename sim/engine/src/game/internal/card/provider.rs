use super::super::{Context, Execution, ObjectIdentities, player_id};
use super::{ExecutionId, Game, Result};
use crate::ir::Generation;

// A provider only reads the board for a declaration and is no execution, so it must not borrow the
// id of one: real executions are numbered from the IR epoch, far below this.
const PROVIDER: ExecutionId = ExecutionId(u64::MAX);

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
        // Providers never stamp what they read, so they need no play time either.
        Ok(self.named_card_execution(
            Context {
                source: source.into(),
                generation: Generation(object.generation),
                controller: player_id(&object.controller)?,
            },
            ids,
            Some(&object.zone),
            PROVIDER,
            0,
        ))
    }
}
