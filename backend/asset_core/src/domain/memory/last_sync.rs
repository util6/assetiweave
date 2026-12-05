use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

fn default_last_sync_schema_version() -> u32 {
    1
}

/// Action performed on a memory node during a sync/commit batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LastSyncNodeAction {
    Created,
    Updated,
}

/// Lightweight node reference recorded in `.state/last_sync.json`.
///
/// Intentionally contains no mutable node summary or status so `.state/projects/<slug>.json`
/// remains the single source of truth for node content and state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct LastSyncNodeEntry {
    #[serde(alias = "project_slug")]
    pub project_slug: String,
    #[serde(alias = "topic_id")]
    pub topic_id: String,
    #[serde(alias = "node_id")]
    pub node_id: String,
    pub action: LastSyncNodeAction,
}

/// Lightweight sync receipt persisted atomically to `.state/last_sync.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct LastSyncReceipt {
    #[serde(default = "default_last_sync_schema_version", alias = "schema_version")]
    pub schema_version: u32,
    #[serde(alias = "synced_at")]
    pub synced_at: String,
    #[serde(default, alias = "scanned_sessions")]
    pub scanned_sessions: usize,
    #[serde(default, alias = "committed_count")]
    pub committed_count: usize,
    #[serde(default)]
    pub nodes: Vec<LastSyncNodeEntry>,
}

impl LastSyncReceipt {
    pub fn new(
        synced_at: impl Into<String>,
        scanned_sessions: usize,
        committed_count: usize,
        nodes: Vec<LastSyncNodeEntry>,
    ) -> Self {
        Self {
            schema_version: 1,
            synced_at: synced_at.into(),
            scanned_sessions,
            committed_count,
            nodes,
        }
    }
}
