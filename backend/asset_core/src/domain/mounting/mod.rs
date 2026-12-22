use super::catalog::AssetKind;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub mod read_models;
pub mod shortcuts;

pub use read_models::*;
pub use shortcuts::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalMountState {
    Mounted,
    NotMounted,
    Conflict,
    Broken,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AppKind {
    Codex,
    Claude,
    Cursor,
    #[serde(rename = "opencode", alias = "open_code")]
    OpenCode,
    Gemini,
    Antigravity,
    #[serde(rename = "openclaw", alias = "open_claw")]
    OpenClaw,
    Kiro,
    Zcode,
    Qoder,
    Hermes,
    #[serde(rename = "codebuddy", alias = "code_buddy")]
    Codebuddy,
    #[serde(rename = "workbuddy", alias = "work_buddy")]
    Workbuddy,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeploymentStrategy {
    ManifestReference,
    #[serde(alias = "symlink")]
    SymlinkToSource,
    #[serde(alias = "copy")]
    CopyToTarget,
    Render,
    Append,
    ConfigMerge,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TargetScope {
    #[default]
    Global,
    Workspace,
}

impl TargetScope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::Workspace => "workspace",
        }
    }

    pub fn from_db_str(raw: &str) -> Self {
        match raw.trim() {
            "workspace" => Self::Workspace,
            _ => Self::Global,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TargetPathRule {
    pub asset_kind: AssetKind,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TargetProfileDescriptor {
    pub id: String,
    pub name: String,
    pub app_kind_compat: Option<AppKind>,
    pub default_targets: Vec<TargetPathRule>,
    pub supported_kinds: Vec<AssetKind>,
    pub deployment_strategy: DeploymentStrategy,
    #[serde(default)]
    pub supported_strategies: Vec<DeploymentStrategy>,
    #[serde(default)]
    pub manifest_path: Option<String>,
    #[serde(default)]
    pub projection_path: Option<String>,
    #[serde(default)]
    pub legacy_paths: Vec<String>,
    pub icon: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RuleSet {
    pub kinds: Vec<AssetKind>,
    pub tags: Vec<String>,
    pub groups: Vec<String>,
    pub sources: Vec<String>,
    pub path_patterns: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileSafety {
    pub allow_remove: bool,
    pub allow_overwrite: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TargetProfile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub app_kind: Option<AppKind>,
    #[serde(default)]
    pub target_provider_id: String,
    #[serde(default)]
    pub scope: TargetScope,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_root: Option<String>,
    pub target_paths: Vec<String>,
    /// Read-only, derived projection resolved from `target_paths` at read/output
    /// boundaries (ADR-0020: never persisted — host paths stay out of SQLite).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub display_target_paths: Vec<String>,
    pub supported_kinds: Vec<AssetKind>,
    pub deployment_strategy: DeploymentStrategy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manifest_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projection_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_reconciled_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_reconcile_status: Option<String>,
    pub enabled: bool,
    pub include: RuleSet,
    pub exclude: RuleSet,
    pub safety: ProfileSafety,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AssetMount {
    pub asset_id: String,
    pub profile_id: String,
    pub enabled: bool,
    pub strategy: DeploymentStrategy,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AssetGroupRules {
    pub source_ids: Vec<String>,
    pub relative_path_globs: Vec<String>,
    pub name_contains: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AssetGroupIconSvg {
    pub paths: Vec<AssetGroupIconPath>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub view_box: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AssetGroupIconPath {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clip_rule: Option<String>,
    pub d: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fill_rule: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AssetGroup {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub color: String,
    pub asset_kind: AssetKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_icon: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_svg: Option<AssetGroupIconSvg>,
    pub enabled: bool,
    pub sort_order: i32,
    pub rules: AssetGroupRules,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AssetGroupMemberOrigin {
    Manual,
    Rule,
    ManualAndRule,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AssetGroupResolvedMember {
    pub asset_id: String,
    pub origin: AssetGroupMemberOrigin,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AssetGroupDetail {
    pub group: AssetGroup,
    pub members: Vec<AssetGroupResolvedMember>,
    pub manual_asset_ids: Vec<String>,
}

#[cfg(test)]
#[path = "mounting_tests.rs"]
mod tests;
