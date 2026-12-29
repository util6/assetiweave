use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{LastSyncNodeEntry, NodeStatus, TopicEvolutionCommitPayload};

/// Independent status patch applied to an existing memory node during an atomic batch commit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MemoryNodeStatusPatch {
    pub project_slug: String,
    pub node_id: String,
    pub new_status: NodeStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_by_session_id: Option<String>,
}

/// Watermark advancement record for a scanned session that produced no topic evolution signal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SkippedSessionWatermark {
    pub project_slug: String,
    pub session_id: String,
    pub turn: u32,
}

/// A single topic evolution item inside a [`BatchMemoryCommitPlan`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BatchMemoryCommitItem {
    pub payload: TopicEvolutionCommitPayload,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scanned_to_turn: Option<u32>,
}

/// Validated-before-write batch commit plan for project memory states and watermarks.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BatchMemoryCommitPlan {
    #[serde(default)]
    pub commits: Vec<BatchMemoryCommitItem>,
    #[serde(default)]
    pub node_updates: Vec<MemoryNodeStatusPatch>,
    #[serde(default)]
    pub skipped_watermarks: Vec<SkippedSessionWatermark>,
}

/// Summary returned after an atomic batch commit completes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BatchMemoryCommitOutcome {
    pub commits_applied: usize,
    pub node_updates_applied: usize,
    pub watermarks_advanced: usize,
    pub sync_entries: Vec<LastSyncNodeEntry>,
    pub touched_projects: Vec<String>,
}
