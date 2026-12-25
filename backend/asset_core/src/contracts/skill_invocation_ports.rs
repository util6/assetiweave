//! Cross-slice read-only Skill catalog and invocation stats ports/DTO contracts (#534 / #537 / #540).
//!
//! `skills` implements [`TrackedSkillCatalogPort`] over enabled `skill_sources`;
//! `conversations` consumes it at read time and implements [`SkillInvocationStatsPort`]
//! directly over the kernel read pool so write paths stay decoupled and no construction
//! cycle forms between slices. Attribution logic lives in the `conversations` slice.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::error::AppResult;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SkillInvocationCountEntry {
    pub skill_id: String,
    pub turn_count: i64,
    pub session_count: i64,
    pub ambiguous_turn_count: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_invoked_at: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SkillInvocationStatsSummary {
    pub by_skill_id: BTreeMap<String, SkillInvocationCountEntry>,
    pub total_turn_invocations: i64,
    pub total_invoked_skills: usize,
}

#[async_trait::async_trait]
pub trait SkillInvocationStatsPort: Send + Sync {
    async fn summarize_skill_invocations(
        &self,
        catalog: &TrackedSkillCatalogSnapshot,
    ) -> AppResult<SkillInvocationStatsSummary>;
}

/// Default empty port implementation for isolated slice test harnesses.
#[derive(Debug, Default)]
pub struct NoopSkillInvocationStatsPort;

#[async_trait::async_trait]
impl SkillInvocationStatsPort for NoopSkillInvocationStatsPort {
    async fn summarize_skill_invocations(
        &self,
        _catalog: &TrackedSkillCatalogSnapshot,
    ) -> AppResult<SkillInvocationStatsSummary> {
        Ok(SkillInvocationStatsSummary::default())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TrackedSkillDescriptor {
    pub skill_id: String,
    pub slug: String,
    pub name: String,
    pub source_id: String,
    pub source_name: String,
    /// `git_repo` | `system` | `library` | `local_folder` | `app_import`
    pub origin_type: String,
    pub relative_path: String,
    pub stored_path: String,
    pub entry_file: String,
    pub resolved_real_path: Option<String>,
    pub git_remote_url: Option<String>,
    pub mounted_provider_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SkillLocalPathRemappingEntry {
    pub raw_path_key: String,
    pub target_skill_id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TrackedSkillCatalogSnapshot {
    pub skills: Vec<TrackedSkillDescriptor>,
    pub remappings: Vec<SkillLocalPathRemappingEntry>,
}

#[async_trait::async_trait]
pub trait TrackedSkillCatalogPort: Send + Sync {
    async fn load_tracked_skill_catalog(&self) -> AppResult<TrackedSkillCatalogSnapshot>;
}

/// Default empty port implementation for isolated slice test harnesses.
#[derive(Debug, Default)]
pub struct NoopTrackedSkillCatalogPort;

#[async_trait::async_trait]
impl TrackedSkillCatalogPort for NoopTrackedSkillCatalogPort {
    async fn load_tracked_skill_catalog(&self) -> AppResult<TrackedSkillCatalogSnapshot> {
        Ok(TrackedSkillCatalogSnapshot::default())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillInvocationFact {
    pub skill_slug: String,
    pub adapter_id: String,
    pub raw_skill_path: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SkillInvocationResolutionStatus {
    Resolved,
    AmbiguousMultiSource,
    NeedsRemapping,
    Unmatched,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ResolvedSkillCandidate {
    pub skill_id: String,
    pub skill_name: String,
    pub slug: String,
    pub source_id: String,
    pub source_name: String,
    pub origin_type: String,
    pub display_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_remote_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ResolvedSkillInvocation {
    pub turn_index: i64,
    pub occurrence_index: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub char_start: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub char_end: Option<i64>,
    pub skill_slug: String,
    pub syntax_kind: String,
    pub raw_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_skill_path: Option<String>,
    pub status: SkillInvocationResolutionStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_remote_url: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<ResolvedSkillCandidate>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillAttributionResult {
    pub status: SkillInvocationResolutionStatus,
    pub resolved: Option<ResolvedSkillCandidate>,
    pub candidates: Vec<ResolvedSkillCandidate>,
}
