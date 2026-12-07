use super::turn_state::SavedField;
use super::{Game, Seat, list, string};
use crate::{Result, invalid};
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::sync::Arc;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct RandomScripts {
    #[serde(default, skip_serializing_if = "SavedField::is_omitted")]
    dice: SavedField<Arc<[Value]>>,
    #[serde(default, skip_serializing_if = "SavedField::is_omitted")]
    first_chooser: SavedField<Seat>,
    #[serde(default, skip_serializing_if = "SavedField::is_omitted")]
    random_selections: SavedField<Arc<[Value]>>,
    #[serde(default, skip_serializing_if = "SavedField::is_omitted")]
    shuffles: SavedField<Arc<[Value]>>,
    #[serde(flatten)]
    other: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RandomCursors {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dice: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    random_selections: Option<usize>,
}

impl Game {
    /// An explicit null names no chooser, unlike an omitted script that defaults to P1.
    pub(super) fn first_chooser(&self) -> Option<Seat> {
        match self
            .state
            .random
            .as_ref()
            .map(|scripts| &scripts.first_chooser)
        {
            None | Some(SavedField::Omitted) => Some(Seat::P1),
            Some(SavedField::Null) => None,
            Some(SavedField::Value(seat)) => Some(*seat),
        }
    }

    pub(super) fn scripted_shuffle(&self) -> Option<&Value> {
        self.state
            .random
            .as_ref()?
            .shuffles
            .value()?
            .get(self.state.random_index)
    }

    pub(super) fn clear_random_scripts(&mut self) {
        if let Some(scripts) = self.state.random.as_mut() {
            let scripts = Arc::make_mut(scripts);
            scripts.shuffles = SavedField::Omitted;
            scripts.random_selections = SavedField::Omitted;
            scripts.dice = SavedField::Omitted;
        }
    }

    fn bounded_random(&mut self, bound: u64) -> Result<u64> {
        self.state.rng.bounded(bound)
    }

    pub(super) fn random_members(
        &mut self,
        mut candidates: Vec<String>,
        count: usize,
    ) -> Result<Vec<String>> {
        let count = count.min(candidates.len());
        if count == 0 {
            return Ok(vec![]);
        }
        if let Some(scripts) = self.state.random.clone()
            && !scripts.random_selections.is_omitted()
        {
            let cursor = &mut self.state.random_cursors.random_selections;
            let index = cursor.unwrap_or_default();
            let step = scripts
                .random_selections
                .value()
                .and_then(|steps| steps.get(index))
                .ok_or_else(|| invalid("missing or exhausted random_selections script"))?;
            let consumed = index.saturating_add(1);
            *cursor = Some(consumed);
            return self.scripted_selection(step, &candidates, count, consumed);
        }
        let mut chosen = Vec::new();
        for _ in 0..count {
            let bound = u64::try_from(candidates.len()).map_err(invalid)?;
            let index = usize::try_from(self.bounded_random(bound)?).map_err(invalid)?;
            chosen.push(candidates.remove(index));
        }
        Ok(chosen)
    }

    fn scripted_selection(
        &self,
        script: &Value,
        candidates: &[String],
        count: usize,
        consumed: usize,
    ) -> Result<Vec<String>> {
        if script["n"].as_u64() != u64::try_from(consumed).ok() {
            return Err(invalid("random selection script occurrence mismatch"));
        }
        for id in candidates {
            let object = self.object(id)?;
            if script["from"] != format!("{}.{}", object.controller, object.zone) {
                return Err(invalid("random selection script origin mismatch"));
            }
        }
        let result = list(&script["result"]);
        let mut seen = BTreeSet::new();
        if result.len() != count
            || result.iter().any(|id| {
                !id.as_str()
                    .is_some_and(|id| candidates.iter().any(|candidate| candidate == id))
                    || !seen.insert(id.to_string())
            })
        {
            return Err(invalid("random selection script is not a valid subset"));
        }
        Ok(result.iter().map(|id| string(id).to_owned()).collect())
    }

    pub(super) fn roll_die(&mut self) -> Result<i64> {
        if let Some(scripts) = self.state.random.clone()
            && !scripts.dice.is_omitted()
        {
            let cursor = &mut self.state.random_cursors.dice;
            let index = cursor.unwrap_or_default();
            let value = scripts
                .dice
                .value()
                .and_then(|steps| steps.get(index))
                .ok_or_else(|| invalid("missing or exhausted dice script"))?;
            *cursor = Some(index.saturating_add(1));
            return value
                .as_i64()
                .filter(|n| (1..=6).contains(n))
                .ok_or_else(|| invalid("scripted die must be an integer from one to six"));
        }
        i64::try_from(self.bounded_random(6)?.saturating_add(1)).map_err(invalid)
    }
}
