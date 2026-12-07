use alloc::collections::BTreeSet;
use alloc::sync::Arc;
use serde_json::Value;

use super::Game;
use super::internal::memo::memoized;
use crate::Result;

impl Game {
    pub(super) fn keywords(&self, id: &str) -> Result<Arc<BTreeSet<String>>> {
        memoized(
            self.content(),
            id,
            |facts| &mut facts.keywords,
            || {
                let mut keywords = match self.internal_keywords(id)? {
                    Some(keywords) => keywords,
                    None => self.setup_keywords(id)?,
                };
                keywords.extend(self.internal_granted_keywords(id)?);
                Ok(Arc::new(keywords))
            },
        )
    }

    pub(super) fn setup_keywords(&self, id: &str) -> Result<BTreeSet<String>> {
        let object = self.object(id)?;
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
