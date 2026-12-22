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
