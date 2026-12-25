use super::Asset;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize)]
pub struct AppOverview {
    pub source_count: usize,
    pub asset_count: usize,
    pub profile_count: usize,
    pub last_scan_status: String,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Serialize)]
pub struct CatalogAsset {
    #[serde(flatten)]
    pub asset: Asset,
    pub display_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repository: Option<GitRepositoryInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backup_status: Option<SkillBackupAssetStatus>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden_asset_ids: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq, Serialize)]
pub struct GitRepositoryInfo {
    pub root_path: String,
    pub display_root_path: String,
    pub remote_url: Option<String>,
    pub web_url: Option<String>,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Serialize)]
pub struct SkillBackupAssetStatus {
    pub state: SkillBackupState,
    pub backup_path: Option<String>,
    pub display_backup_path: Option<String>,
    pub hidden_asset_ids: Vec<String>,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillBackupState {
    BackedUp,
    Downloaded,
}

#[derive(Debug, Clone, Serialize)]
pub struct SkillBackupSettings {
    pub root_path: String,
    pub expanded_root_path: String,
    pub default_root_path: String,
    pub display_root_path: String,
    pub display_default_root_path: String,
    pub is_default_root: bool,
    pub exists: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SkillRemoteSource {
    pub asset_id: String,
    pub provider: String,
    pub source_url: String,
    pub repo_url: String,
    pub branch: String,
    pub path: Option<String>,
    pub acquired_at: String,
    pub acquired_tree_sha: Option<String>,
    pub local_content_hash: Option<String>,
    pub last_checked_at: Option<String>,
    pub latest_tree_sha: Option<String>,
    pub status: String,
    pub message: Option<String>,
}

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum RehydrateMode {
    #[default]
    Branch,
    CommitSha,
}

fn default_rehydrate_reconcile() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RehydrateParams {
    #[serde(default, alias = "source_id")]
    pub source_id: Option<String>,
    #[serde(default)]
    pub mode: RehydrateMode,
    #[serde(default, alias = "dry_run")]
    pub dry_run: bool,
    #[serde(default = "default_rehydrate_reconcile")]
    pub reconcile: bool,
}

impl Default for RehydrateParams {
    fn default() -> Self {
        Self {
            source_id: None,
            mode: RehydrateMode::Branch,
            dry_run: false,
            reconcile: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RehydrateSourceOutcome {
    pub source_id: String,
    pub source_name: String,
    pub root_path: String,
    pub repo_root: Option<String>,
    pub remote_url: Option<String>,
    pub action: String,
    pub checked_out_sha: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RehydrateUpstreamOutcome {
    pub skill_id: String,
    pub repo_url: String,
    pub branch: String,
    pub subpath: Option<String>,
    pub action: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RehydrateResult {
    pub dry_run: bool,
    pub mode: RehydrateMode,
    pub sources: Vec<RehydrateSourceOutcome>,
    pub upstreams: Vec<RehydrateUpstreamOutcome>,
    pub rescanned_skill_count: usize,
    pub reconcile_results: Vec<super::super::mounting::TargetReconcileResult>,
}
