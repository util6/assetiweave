use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::mounting::AppKind;

pub mod read_models;
pub use read_models::*;

mod classifier_rules;
pub use classifier_rules::*;

pub mod skill_frontmatter;
pub use skill_frontmatter::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    Prompt,
    Rule,
    Memory,
    Skill,
    Mcp,
    Agent,
    Command,
    Workflow,
    Profile,
    Custom,
    Unclassified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AssetFormat {
    Markdown,
    Json,
    Yaml,
    Toml,
    Directory,
    Script,
    Sqlite,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Local,
    GitCheckout,
    Import,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SourceScannerKind {
    Skill,
    Mcp,
    Prompt,
    Rule,
    Mixed,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SourceOrigin {
    GitRepo,
    LocalFolder,
    AppTarget,
    AppLocal,
    AssetiweaveLibrary,
    AssetiweaveSystem,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GitSyncStatus {
    Clean,
    Dirty,
    Ahead,
    Behind,
    Diverged,
    Unreachable,
    MissingLocal,
}

impl GitSyncStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Clean => "clean",
            Self::Dirty => "dirty",
            Self::Ahead => "ahead",
            Self::Behind => "behind",
            Self::Diverged => "diverged",
            Self::Unreachable => "unreachable",
            Self::MissingLocal => "missing_local",
        }
    }

    pub fn from_db_str(raw: &str) -> Option<Self> {
        match raw.trim() {
            "clean" => Some(Self::Clean),
            "dirty" => Some(Self::Dirty),
            "ahead" => Some(Self::Ahead),
            "behind" => Some(Self::Behind),
            "diverged" => Some(Self::Diverged),
            "unreachable" => Some(Self::Unreachable),
            "missing_local" => Some(Self::MissingLocal),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Source {
    pub id: String,
    pub name: String,
    pub kind: SourceKind,
    pub root_path: String,
    pub scanner_kind: SourceScannerKind,
    pub source_origin: SourceOrigin,
    pub repo_root: Option<String>,
    pub scan_root: String,
    #[serde(default)]
    pub git_remote_url: Option<String>,
    #[serde(default)]
    pub git_branch: Option<String>,
    #[serde(default)]
    pub git_commit_sha: Option<String>,
    #[serde(default)]
    pub git_last_fetched_at: Option<String>,
    #[serde(default)]
    pub git_sync_status: Option<GitSyncStatus>,
    pub origin_app_kind: Option<AppKind>,
    #[serde(default)]
    pub origin_provider_id: Option<String>,
    pub include_globs: Vec<String>,
    pub exclude_globs: Vec<String>,
    pub default_kind: Option<AssetKind>,
    pub enabled: bool,
    pub priority: i32,
    pub last_scanned_at: Option<String>,
    pub last_scan_status: Option<String>,
}

pub const SYSTEM_SKILL_SOURCE_ID: &str = "assetiweave-system-skills";

pub fn system_skill_source(root_path: String) -> Source {
    Source {
        id: SYSTEM_SKILL_SOURCE_ID.to_string(),
        name: "AssetIWeave System Skills".to_string(),
        kind: SourceKind::Local,
        root_path,
        scanner_kind: SourceScannerKind::Skill,
        source_origin: SourceOrigin::AssetiweaveSystem,
        repo_root: None,
        scan_root: String::new(),
        git_remote_url: None,
        git_branch: None,
        git_commit_sha: None,
        git_last_fetched_at: None,
        git_sync_status: None,
        origin_app_kind: None,
        origin_provider_id: None,
        include_globs: vec!["**/SKILL.md".to_string()],
        exclude_globs: vec![
            "**/.git/**".to_string(),
            "**/node_modules/**".to_string(),
            "**/target/**".to_string(),
            "**/dist/**".to_string(),
        ],
        default_kind: Some(AssetKind::Skill),
        enabled: true,
        priority: -200,
        last_scanned_at: None,
        last_scan_status: Some("pending".to_string()),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Asset {
    pub id: String,
    pub source_id: String,
    #[serde(default)]
    pub slug: String,
    pub name: String,
    pub kind: AssetKind,
    #[serde(default = "default_asset_detector_id")]
    pub detector_id: String,
    #[serde(default = "default_asset_detector_version")]
    pub detector_version: u32,
    pub format: AssetFormat,
    /// 相对来源根目录的路径，始终使用 `/` 分隔符。
    pub relative_path: String,
    /// 便携存储路径：用户目录与系统数据目录折叠为 `~/`、`@config/`、`@local-data/`
    /// 等锚点，只在当前主机无法折叠时才回退为绝对路径。
    ///
    /// 严禁直接把它当作可访问的绝对路径使用，读取 I/O 前必须经
    /// `path_utils::expand_path` / `path_utils::resolve_asset_path` 展开。
    pub stored_path: String,
    pub entry_file: Option<String>,
    pub description: Option<String>,
    #[serde(default)]
    pub invocation_mode: SkillInvocationMode,
    pub content_hash: Option<String>,
    #[serde(default)]
    pub metadata: SkillMetadata,
    pub discovered_at: String,
    pub updated_at: String,
}

impl Asset {
    pub fn effective_slug(&self) -> &str {
        let trimmed = self.slug.trim();
        if trimmed.is_empty() {
            self.name.trim()
        } else {
            trimmed
        }
    }
}

fn default_asset_detector_id() -> String {
    "legacy.classifier".to_string()
}

fn default_asset_detector_version() -> u32 {
    1
}

pub fn stable_asset_id(source_id: &str, relative_path: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(source_id.as_bytes());
    hasher.update(b":");
    hasher.update(relative_path.as_bytes());
    format!("{:x}", hasher.finalize())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SourceProbeCandidate {
    pub name: String,
    pub path: String,
    pub relative_path: String,
    pub is_git_repo: bool,
    pub remote_url: Option<String>,
    pub skill_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SourceProbeResult {
    pub root_path: String,
    pub is_container: bool,
    pub default_source_origin: SourceOrigin,
    pub candidates: Vec<SourceProbeCandidate>,
}

#[cfg(test)]
#[path = "catalog_tests.rs"]
mod tests;
