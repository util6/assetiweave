use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const CLI_INSTALL_META_FILE_NAME: &str = "cli-install-meta.json";
pub const CLI_INSTALL_META_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CliManagedBy {
    Desktop,
    Standalone,
}

impl CliManagedBy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Desktop => "desktop",
            Self::Standalone => "standalone",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CliInstallMetadata {
    pub schema_version: u32,
    pub managed_by: CliManagedBy,
    pub installed_version: String,
    pub installed_sha256: String,
    pub install_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop_app_path: Option<String>,
    #[serde(default)]
    pub path_auto_configured_once: bool,
    pub updated_at: String,
}

pub fn cli_install_meta_path(home_dir: &Path) -> PathBuf {
    home_dir.join(CLI_INSTALL_META_FILE_NAME)
}

pub fn parse_cli_install_metadata(raw: &str) -> Result<CliInstallMetadata, serde_json::Error> {
    serde_json::from_str(raw)
}

pub fn serialize_cli_install_metadata(
    meta: &CliInstallMetadata,
) -> Result<String, serde_json::Error> {
    serde_json::to_string_pretty(meta)
}

#[cfg(test)]
#[path = "cli_install_meta_tests.rs"]
mod tests;
