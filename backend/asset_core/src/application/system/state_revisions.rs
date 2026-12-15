use crate::backend::application::prelude::*;
use crate::backend::application::AppResult;
use crate::backend::domain::StateDomain;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The five domain revisions as exposed to hosts (Tauri / CLI / desktop).
///
/// Kept as a flat identifier → revision map so cross-process consumers can
/// diff two snapshots without knowing the domain enum, while callers inside
/// this crate can use [`StateRevisionsView::revision`] with the typed enum.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StateRevisionsView {
    /// Always contains every domain; unwritten domains are `0`.
    pub revisions: BTreeMap<String, i64>,
}

impl StateRevisionsView {
    /// Typed lookup; `0` for a domain never written.
    pub fn revision(&self, domain: StateDomain) -> i64 {
        self.revisions.get(domain.as_str()).copied().unwrap_or(0)
    }
}

impl AppService {
    /// Read all five domain revisions (#345 / T13, #438 / T05).
    ///
    /// One primary-key range read; missing domains read as `0`, never an error.
    /// This is the doorbell payload other processes poll — never a business
    /// table scan.
    pub async fn state_revisions(&self) -> AppResult<StateRevisionsView> {
        let snapshot = crate::backend::store::load_state_revisions_sqlx(self.db.pool()).await?;
        Ok(StateRevisionsView {
            revisions: snapshot
                .entries()
                .map(|(domain, revision)| (domain.as_str().to_string(), revision))
                .collect(),
        })
    }
}

#[cfg(test)]
#[path = "state_revisions_tests.rs"]
mod tests;
