use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{LastSyncReceipt, MemoryNodeKind, MemoryNodeTodo, SourceAvailability, TodoVerdict};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RecentMemoryStatus {
    Empty,
    Generating,
    Ready,
    UpdateFailed,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RecentMemoryErrorView {
    pub code: String,
    pub message: String,
    pub retryable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RecentMemoryStateView {
    pub status: RecentMemoryStatus,
    pub snapshot: Option<RecentMemorySnapshotView>,
    pub latest_attempt_task_id: Option<String>,
    pub latest_attempt_error: Option<RecentMemoryErrorView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_sync: Option<LastSyncReceipt>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RecentSnapshotPublicationKind {
    Generated,
    Reused,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RecentMemorySnapshotView {
    pub snapshot_id: String,
    pub sequence: i64,
    pub target_watermark: String,
    pub window_start: String,
    pub window_end: String,
    pub window_hours: i64,
    pub publication_kind: RecentSnapshotPublicationKind,
    pub reused_from_snapshot_id: Option<String>,
    pub content_generated_at: String,
    pub published_at: String,
    pub projects: Vec<RecentProjectView>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RecentNodeStatus {
    Completed,
    Continued,
    Unexplored,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RecentNodeTodoView {
    #[serde(default, alias = "why_pending")]
    pub why_pending: String,
    #[serde(default, alias = "next_step")]
    pub next_step: String,
    #[serde(default)]
    pub verdict: TodoVerdict,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        alias = "reality_note"
    )]
    pub reality_note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", alias = "checked_at")]
    pub checked_at: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        alias = "checked_git_head"
    )]
    pub checked_git_head: Option<String>,
}

impl From<MemoryNodeTodo> for RecentNodeTodoView {
    fn from(todo: MemoryNodeTodo) -> Self {
        Self {
            why_pending: todo.why_pending,
            next_step: todo.next_step,
            verdict: todo.verdict,
            reality_note: todo.reality_note,
            checked_at: todo.checked_at,
            checked_git_head: todo.checked_git_head,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RecentTreeNodeView {
    pub id: String,
    #[serde(default, alias = "parent_id")]
    pub parent_id: Option<String>,
    pub status: RecentNodeStatus,
    #[serde(default)]
    pub label: String,
    pub summary: String,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        alias = "recorded_at"
    )]
    pub recorded_at: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        alias = "source_session_id"
    )]
    pub source_session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", alias = "turn_index")]
    pub turn_index: Option<u32>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        alias = "session_title"
    )]
    pub session_title: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        alias = "source_agent"
    )]
    pub source_agent: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        alias = "session_available"
    )]
    pub session_available: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        alias = "parent_summary"
    )]
    pub parent_summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<MemoryNodeKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        alias = "status_reason"
    )]
    pub status_reason: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        alias = "resolved_by_session_id"
    )]
    pub resolved_by_session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub todo: Option<RecentNodeTodoView>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MemoryProjectStateView {
    pub project_key: String,
    pub project_title: String,
    pub project_path: Option<String>,
    pub updated_at: String,
    pub watermark_count: usize,
    pub topics: Vec<RecentTopicView>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RecentTopicView {
    #[serde(alias = "topic_id")]
    pub topic_id: String,
    pub topic: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, alias = "updated_at")]
    pub updated_at: String,
    #[serde(default)]
    pub nodes: Vec<RecentTreeNodeView>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RecentProjectView {
    pub project_key: String,
    pub project_title: String,
    pub project_path: Option<String>,
    pub summary: String,
    pub no_material_change: bool,
    pub latest_activity_at: String,
    pub source_session_count: i64,
    #[serde(default)]
    pub items: Vec<RecentMemoryItemView>,
    #[serde(default)]
    pub topics: Vec<RecentTopicView>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RecentStateProject {
    #[serde(alias = "project_key")]
    pub project_key: String,
    #[serde(default, alias = "project_path")]
    pub project_path: Option<String>,
    #[serde(default, alias = "updated_at")]
    pub updated_at: String,
    #[serde(default)]
    pub topics: Vec<RecentTopicView>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RecentStateFile {
    #[serde(default, alias = "schema_version")]
    pub schema_version: u32,
    #[serde(default, alias = "updated_at")]
    pub updated_at: String,
    #[serde(default)]
    pub projects: Vec<RecentStateProject>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RecentMemoryItemView {
    pub item_id: String,
    pub revision_id: String,
    pub category: String,
    pub status: String,
    pub title: String,
    pub summary: String,
    pub rationale: String,
    pub occurred_at: String,
    pub recommendation_rank: Option<i64>,
    pub source_availability: SourceAvailability,
    pub session_references: Vec<RecentSessionReferenceView>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RecentSessionReferenceView {
    pub source_id: String,
    pub session_id: String,
    pub session_title: String,
    pub source_agent: String,
    pub last_activity_at: String,
    pub available: bool,
    pub unavailable_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct RecentMemoryEventTarget {
    pub record_kind: String,
    pub session_id: String,
    pub turn_id: Option<String>,
    pub block_id: Option<String>,
}
