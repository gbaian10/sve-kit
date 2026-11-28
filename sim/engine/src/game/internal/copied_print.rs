//! Original information is an overlay on the current field generation.
use super::{Execution, Game, Result, seat_name};
use crate::game::{CopiedCharacteristics, PrintedFace, scalar};
use crate::ir::{AbilityOrigin, KeywordId, ObjectOperand, Selector};

impl Game {
    pub(super) fn internal_copy_original(
        &mut self,
        execution: &mut Execution,
        objects: &Selector,
    ) -> Result<()> {
        execution.copied_holder = None;
        let targets = execution.objects(self, objects)?;
        let [target] = targets.as_slice() else {
            return Ok(());
        };
        let id = execution.object_id(*target)?;
        let current = self.object(id)?;
        let controller = seat_name(execution.context.controller)?;
        if current.generation != target.generation.0
            || current.zone != "field"
            || current.controller == controller
            || !self.object_type(id)?.contains("フォロワー")
        {
            return Ok(());
        }
        let holder = execution.object(self, &ObjectOperand::SourceHolder {})?;
        let holder_id = execution.object_id(holder)?.to_owned();
        let source = self.object(&holder_id)?;
        if source.zone != "field"
            || source.generation != holder.generation.0
            || source.controller != controller
        {
            return Ok(());
        }
        let (card, face) = self.internal_effective_print(id)?;
        let (cost_card, cost_face) = self.internal_cost_coordinate(id)?;
        let copy = CopiedCharacteristics {
            print: PrintedFace { card, face },
            cost: PrintedFace {
                card: cost_card.to_owned(),
                face: cost_face,
            },
            replaced_form: source.state["evolved_with"].as_str().map(str::to_owned),
        };
        self.require_internal_abilities(id, "original information copied")?;
        let printed = self.catalog.face(&copy.print.card, copy.print.face)?;
        let (attack, life) = (scalar(&printed["power"]), scalar(&printed["hp"]));
        self.object_mut(&holder_id)?.copied_characteristics = Some(copy);
        self.numeric_replace_base(&holder_id, attack, life)?;
        execution.copied_holder = Some(holder);
        Ok(())
    }

    pub(super) fn internal_copied_evolve_time(&self, execution: &Execution) -> Result<bool> {
        let Some(holder) = execution.copied_holder else {
            return Ok(false);
        };
        let id = execution.object_id(holder)?;
        let current = self.object(id)?;
        if current.generation != holder.generation.0
            || current.zone != "field"
            || current.copied_characteristics.is_none()
        {
            return Ok(false);
        }
        Ok(self.internal_printed_abilities(id)?.iter().any(|ability| {
            matches!(
                ability.node.source.origin,
                AbilityOrigin::Keyword {
                    keyword: KeywordId::OnEvolve,
                    ..
                }
            )
        }))
    }
}
