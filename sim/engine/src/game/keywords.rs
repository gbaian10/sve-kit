use alloc::collections::BTreeSet;
use alloc::sync::Arc;
use serde_json::Value;

use super::Game;
use super::internal::memo::memoized;
use super::object_table::Locate;
use crate::Result;

impl Game {
    pub(super) fn keywords(&self, object: impl Locate) -> Result<Arc<BTreeSet<String>>> {
        let slot = self.locate(object)?;
        memoized(
            self.content(),
            slot,
            |facts| &mut facts.keywords,
            || {
                let mut keywords = match self.internal_keywords(slot)? {
                    Some(keywords) => keywords,
                    None => self.setup_keywords(slot)?,
                };
                keywords.extend(self.internal_granted_keywords(slot)?);
                Ok(Arc::new(keywords))
            },
        )
    }

    pub(super) fn setup_keywords(&self, object: impl Locate) -> Result<BTreeSet<String>> {
        let object = self.object(object)?;
        let mut result: BTreeSet<String> = object
            .state
            .fixture_keywords()
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        if object.state.resource_members("出走").next().is_some() {
            result.insert("rush".into());
        }
        Ok(result)
    }
}
