use super::{AssetMount, PhysicalMountState};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PhysicalMountStateDto {
    Mounted,
    NotMounted,
    Conflict,
    Broken,
}

impl From<PhysicalMountState> for PhysicalMountStateDto {
    fn from(value: PhysicalMountState) -> Self {
        match value {
            PhysicalMountState::Mounted => Self::Mounted,
            PhysicalMountState::NotMounted => Self::NotMounted,
            PhysicalMountState::Conflict => Self::Conflict,
            PhysicalMountState::Broken => Self::Broken,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetMountStatus {
    pub asset_id: String,
    pub profile_id: String,
    pub target_dir: String,
    pub target_path: String,
    pub display_target_dir: String,
    pub display_target_path: String,
    pub display_linked_source: Option<String>,
    pub state: PhysicalMountStateDto,
    pub linked_source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drift_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TargetReconcileResult {
    pub target_id: String,
    pub strategy: super::DeploymentStrategy,
    pub dry_run: bool,
    pub manifest_path: Option<String>,
    pub projection_path: Option<String>,
    pub applied_count: usize,
    pub removed_count: usize,
    pub skipped_conflicts: Vec<String>,
    pub changed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MigrateTargetToManifestResult {
    pub target_id: String,
    pub dry_run: bool,
    pub manifest_path: String,
    pub projection_path: String,
    pub migrated_skills: Vec<String>,
    pub removed_symlinks: Vec<String>,
    pub skipped_entries: Vec<String>,
    pub verified: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetMountUpdateResult {
    pub mount: AssetMount,
    pub status: AssetMountStatus,
}

#[derive(Debug, Clone, Serialize)]
pub struct AssetGroupMountError {
    pub asset_id: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ApplyAssetGroupMountResult {
    pub group_id: String,
    pub profile_id: String,
    pub enabled: bool,
    pub requested_count: usize,
    pub updated_count: usize,
    pub error_count: usize,
    pub mounts: Vec<AssetMount>,
    pub statuses: Vec<AssetMountStatus>,
    pub errors: Vec<AssetGroupMountError>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct SkillGroupExclusiveMountItem {
    pub asset_id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct SkillGroupExclusiveMountSkippedItem {
    pub asset_id: String,
    pub name: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct SkillGroupExclusiveMountError {
    pub asset_id: String,
    pub name: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SkillGroupExclusiveMountPreview {
    pub profile_id: String,
    pub group_ids: Vec<String>,
    pub selected_skill_ids: Vec<String>,
    pub keep: Vec<SkillGroupExclusiveMountItem>,
    pub mount: Vec<SkillGroupExclusiveMountItem>,
    pub unmount: Vec<SkillGroupExclusiveMountItem>,
    pub skipped: Vec<SkillGroupExclusiveMountSkippedItem>,
    pub keep_count: usize,
    pub mount_count: usize,
    pub unmount_count: usize,
    pub skipped_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetNameConflictMember {
    pub asset_id: String,
    pub name: String,
    pub source_id: String,
    pub source_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetNameConflict {
    pub link_name: String,
    pub members: Vec<AssetNameConflictMember>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ApplySkillGroupExclusiveMountResult {
    #[serde(flatten)]
    pub preview: SkillGroupExclusiveMountPreview,
    pub statuses: Vec<AssetMountStatus>,
    pub errors: Vec<SkillGroupExclusiveMountError>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillMountOperationError {
    pub asset_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_name: Option<String>,
    pub message: String,
}

/// Per-target-profile outcome of a batch skill mount/unmount operation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillBatchProfileOutcome {
    pub profile_id: String,
    pub profile_name: String,
    pub asset_ids: Vec<String>,
    pub requested_count: usize,
    pub updated_count: usize,
    pub error_count: usize,
    #[serde(default)]
    pub results: Vec<AssetMountUpdateResult>,
    #[serde(default)]
    pub preview: Vec<AssetMountStatus>,
    #[serde(default)]
    pub errors: Vec<SkillMountOperationError>,
}

/// Outcome of an explicit multi-skill x multi-profile batch mount/unmount.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillBatchMountOutcome {
    pub dry_run: bool,
    pub enabled: bool,
    pub requested_count: usize,
    pub updated_count: usize,
    pub error_count: usize,
    #[serde(default)]
    pub results: Vec<SkillBatchProfileOutcome>,
    #[serde(default)]
    pub errors: Vec<SkillMountOperationError>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillGroupUnionSummary {
    pub group_id: String,
    pub group_name: String,
    pub member_count: usize,
}

/// Outcome of a multi-group union overlay mount/unmount across profiles.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillGroupUnionMountOutcome {
    pub dry_run: bool,
    pub enabled: bool,
    pub group_ids: Vec<String>,
    #[serde(default)]
    pub groups: Vec<SkillGroupUnionSummary>,
    pub requested_count: usize,
    pub updated_count: usize,
    pub error_count: usize,
    #[serde(default)]
    pub results: Vec<SkillBatchProfileOutcome>,
    #[serde(default)]
    pub errors: Vec<SkillMountOperationError>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SkillDoctorIssue {
    pub category: String,
    pub severity: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub message: String,
    pub remediation: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SkillDoctorReport {
    pub healthy: bool,
    pub issue_count: usize,
    pub error_count: usize,
    pub warning_count: usize,
    pub checked_targets: usize,
    pub checked_sources: usize,
    pub checked_skills: usize,
    pub issues: Vec<SkillDoctorIssue>,
}
