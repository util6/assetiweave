use crate::adapters::runner::types::ExternalAdapterValidationResult;
use crate::model::ConversationAdapterPackageRecordKind;
use asset_core::contracts::{InfraError, InfraResult};
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use std::fs;
use std::path::Path;
use std::path::PathBuf;

use super::package_manifest::snapshot_conversation_adapter_package;

const PACKAGE_MANIFEST_FILE: &str = "conversation-adapter-package.json";
const SUPPORTED_CORE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Version-independent input contract for installing a conversation adapter
/// package. Catalogs provide discovery metadata; the package installer only
/// consumes this normalized spec.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ConversationAdapterPackageInstallSpec {
    pub id: String,
    pub name: String,
    pub version: String,
    pub record_kind: ConversationAdapterPackageRecordKind,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub adapter_id: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub homepage_url: Option<String>,
    #[serde(default)]
    pub repository_url: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub manifest_file: Option<String>,
    #[serde(default)]
    pub package_manifest_file: Option<String>,
    #[serde(default)]
    pub expected_content_hash: Option<String>,
    #[serde(default)]
    pub expected_package_hash: Option<String>,
    #[serde(default)]
    pub expected_artifact_hash: Option<String>,
    #[serde(default)]
    pub artifact_size: Option<u64>,
    pub source: ConversationAdapterPackageInstallSource,
}

impl ConversationAdapterPackageInstallSpec {
    pub fn package_id(&self) -> &str {
        &self.id
    }

    pub fn adapter_key(&self) -> &str {
        self.adapter_id.as_deref().unwrap_or(&self.id)
    }

    pub fn manifest_file_name(&self) -> InfraResult<String> {
        clean_package_file_name(self.manifest_file.as_deref(), "conversation-adapter.json")
    }

    pub fn package_manifest_file_name(&self) -> InfraResult<String> {
        clean_package_file_name(
            self.package_manifest_file.as_deref(),
            "conversation-adapter-package.json",
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ConversationAdapterPackageInstallSource {
    #[serde(rename = "type")]
    pub kind: ConversationAdapterPackageInstallSourceKind,
    pub url: String,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConversationAdapterPackageInstallSourceKind {
    Github,
    ArtifactZip,
    LocalDirectory,
}

fn clean_package_file_name(value: Option<&str>, default: &str) -> InfraResult<String> {
    let value = value.unwrap_or(default);
    let path = Path::new(value);
    if path.is_absolute()
        || path.components().count() != 1
        || path
            .file_name()
            .and_then(|name| name.to_str())
            .is_none_or(|name| name.is_empty() || name == "." || name == "..")
    {
        return Err(InfraError::external(format!(
            "package manifest file name is invalid: {value}"
        )));
    }
    Ok(value.to_string())
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ConversationAdapterPackageManifest {
    #[serde(alias = "schemaVersion")]
    pub schema_version: u32,
    #[serde(alias = "packageId")]
    pub package_id: String,
    /// 清单自声明的适配器 id（#322）。
    ///
    /// 可选：9 个内置包与历史用户包都未声明，保持 `None` 继续可用；一旦声明，
    /// 必须与适配器清单的 `id` 完全一致，否则预检直接阻断。
    #[serde(default, alias = "adapterId", skip_serializing_if = "Option::is_none")]
    pub adapter_id: Option<String>,
    pub name: String,
    pub version: String,
    #[serde(alias = "minCoreVersion")]
    pub min_core_version: String,
    #[serde(alias = "recordKind")]
    pub record_kind: ConversationAdapterPackageRecordKind,
    #[serde(alias = "adapterManifest")]
    pub adapter_manifest: String,
    #[serde(default)]
    pub capabilities: Vec<String>,
    pub runtime: ConversationAdapterPackageRuntime,
    #[serde(default)]
    pub changelog: Vec<ConversationAdapterPackageChangelogEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ConversationAdapterPackageRuntime {
    pub protocol: ConversationAdapterPackageRuntimeProtocol,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ConversationAdapterPackageRuntimeProtocol {
    HttpJsonV1,
    EmbeddedJs,
}

impl ConversationAdapterPackageRuntimeProtocol {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::HttpJsonV1 => "http-json-v1",
            Self::EmbeddedJs => "embedded-js",
        }
    }
}

pub(crate) fn reject_retired_runtime_protocol_json(raw: &str, context: &str) -> InfraResult<()> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(raw) else {
        return Ok(());
    };
    if let Some(protocol) = value
        .get("runtime")
        .and_then(|runtime| runtime.get("protocol"))
        .and_then(serde_json::Value::as_str)
    {
        if protocol == "stdio-ndjson-v1" {
            return Err(InfraError::Validation(format!(
                "{context}: legacy runtime protocol 'stdio-ndjson-v1' is retired (ADR-0030); upgrade this package via the marketplace or `aiwc conversation adapter upgrade` to an embedded-js package"
            )));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ConversationAdapterPackageChangelogEntry {
    pub version: String,
    #[serde(default)]
    pub date: Option<String>,
    #[serde(default)]
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConversationAdapterPackageValidationResult {
    pub manifest_path: String,
    pub adapter_manifest_path: String,
    pub content_hash: String,
    pub manifest: ConversationAdapterPackageManifest,
    pub adapter_validation: ExternalAdapterValidationResult,
}

/// Conversation's implementation of the kernel domain seam. The package
/// manifest remains fully conversation-specific; the kernel only receives the
/// normalized identity and compatibility projection.
pub struct ConversationAdapterPackageSystem;

impl asset_core::extensions::DomainPackageSystem for ConversationAdapterPackageSystem {
    fn kind(&self) -> asset_core::extensions::PackageKind {
        asset_core::extensions::PackageKind::ConversationAdapter
    }

    fn inspect(
        &self,
        dir: &Path,
    ) -> Result<asset_core::extensions::InspectedPackage, asset_core::extensions::ExtensionError>
    {
        let validation = validate_conversation_adapter_package_dir(dir).map_err(|reason| {
            asset_core::extensions::ExtensionError::ManifestInvalid {
                package_id: dir.to_string_lossy().to_string(),
                reason: reason.to_string(),
            }
        })?;
        let adapter_manifest = &validation.adapter_validation.manifest;
        let version = semver::Version::parse(&validation.manifest.version).map_err(|error| {
            asset_core::extensions::ExtensionError::ManifestInvalid {
                package_id: validation.manifest.package_id.clone(),
                reason: format!("invalid package version: {error}"),
            }
        })?;
        let identity = asset_core::extensions::PackageIdentity {
            kind: asset_core::extensions::PackageKind::ConversationAdapter,
            package_id: validation.manifest.package_id.clone(),
            version,
        };
        let adapter_identity = adapter_manifest.package_identity().map_err(|error| {
            asset_core::extensions::ExtensionError::ManifestInvalid {
                package_id: identity.package_id.clone(),
                reason: error.to_string(),
            }
        })?;
        if adapter_identity.version != identity.version {
            return Err(asset_core::extensions::ExtensionError::ManifestInvalid {
                package_id: identity.package_id.clone(),
                reason: format!(
                    "package and adapter versions differ: {} != {}",
                    identity.version, adapter_identity.version
                ),
            });
        }
        let core_requirement = semver::VersionReq::parse(&validation.manifest.min_core_version)
            .map_err(
                |error| asset_core::extensions::ExtensionError::ManifestInvalid {
                    package_id: identity.package_id.clone(),
                    reason: format!("invalid minCoreVersion: {error}"),
                },
            )?;
        let mut compatibility = adapter_manifest.compatibility();
        compatibility.core_requirement = Some(core_requirement);
        Ok(asset_core::extensions::InspectedPackage {
            identity,
            compatibility,
            invocation: adapter_manifest.process_invocation(dir),
            availability_probe: adapter_manifest.availability_probe(),
            model_discovery_probe: None,
            install_dir: dir.to_path_buf(),
        })
    }
}

pub fn validate_conversation_adapter_package_dir(
    package_root: &Path,
) -> InfraResult<ConversationAdapterPackageValidationResult> {
    if !package_root.is_dir() {
        return Err(InfraError::external(format!(
            "conversation adapter package root is not a directory: {}",
            package_root.display()
        )));
    }
    let manifest_path = package_root.join(PACKAGE_MANIFEST_FILE);
    let manifest_text = fs::read_to_string(&manifest_path).map_err(InfraError::external)?;
    reject_retired_runtime_protocol_json(
        &manifest_text,
        &format!("conversation adapter package {}", package_root.display()),
    )?;
    let manifest: ConversationAdapterPackageManifest =
        serde_json::from_str(&manifest_text).map_err(InfraError::external)?;
    validate_package_manifest_shape(&manifest)?;

    let adapter_manifest_relative =
        safe_package_relative_path("adapter manifest", &manifest.adapter_manifest)?;
    let adapter_manifest_path = package_root.join(adapter_manifest_relative);
    if !adapter_manifest_path.is_file() {
        return Err(InfraError::external(format!(
            "conversation adapter package adapter manifest not found: {}",
            adapter_manifest_path.display()
        )));
    }
    let adapter_validation = super::external::validate_external_adapter_manifest(
        &adapter_manifest_path.to_string_lossy(),
    )?;
    let content_hash = hash_conversation_adapter_package_dir(package_root)?;
    Ok(ConversationAdapterPackageValidationResult {
        manifest_path: manifest_path.to_string_lossy().to_string(),
        adapter_manifest_path: adapter_manifest_path.to_string_lossy().to_string(),
        content_hash,
        manifest,
        adapter_validation,
    })
}

/// 整包内容指纹：由 [`snapshot_conversation_adapter_package`] 的确定性清单派生。
///
/// 该函数不再自带遍历，避免「哈希门禁」与「文件树差异」各自维护一套忽略规则。
pub fn hash_conversation_adapter_package_dir(package_root: &Path) -> InfraResult<String> {
    Ok(snapshot_conversation_adapter_package(package_root)?.content_hash)
}

fn validate_package_manifest_shape(
    manifest: &ConversationAdapterPackageManifest,
) -> InfraResult<()> {
    if manifest.schema_version != 1 {
        return Err(InfraError::external(
            "conversation adapter package schema_version must be 1".to_string(),
        ));
    }
    validate_safe_id("conversation adapter package id", &manifest.package_id)?;
    if manifest.name.trim().is_empty() {
        return Err(InfraError::external(
            "conversation adapter package name is required".to_string(),
        ));
    }
    if manifest.version.trim().is_empty() {
        return Err(InfraError::external(
            "conversation adapter package version is required".to_string(),
        ));
    }
    validate_min_core_version(&manifest.min_core_version)?;
    safe_package_relative_path("adapter manifest", &manifest.adapter_manifest)?;
    if manifest.capabilities.is_empty() {
        return Err(InfraError::external(
            "conversation adapter package capabilities are required".to_string(),
        ));
    }
    Ok(())
}

fn validate_safe_id(field: &str, value: &str) -> InfraResult<()> {
    let value = value.trim();
    let valid = !value.is_empty()
        && value != "."
        && value != ".."
        && value.chars().all(|character| {
            character.is_ascii_lowercase()
                || character.is_ascii_digit()
                || matches!(character, '-' | '_' | '.')
        });
    if !valid {
        return Err(InfraError::external(format!(
            "{field} must be a safe path segment: {value}"
        )));
    }
    Ok(())
}

fn validate_min_core_version(value: &str) -> InfraResult<()> {
    let minimum = value.trim().trim_start_matches('v');
    if minimum.is_empty() {
        return Err(InfraError::external(
            "conversation adapter package min_core_version is required".to_string(),
        ));
    }
    if compare_core_versions(SUPPORTED_CORE_VERSION, minimum).is_lt() {
        return Err(InfraError::external(format!(
            "conversation adapter package requires AssetIWeave core >= {minimum}"
        )));
    }
    Ok(())
}

fn compare_core_versions(left: &str, right: &str) -> std::cmp::Ordering {
    let left_parts = version_parts(left);
    let right_parts = version_parts(right);
    for index in 0..left_parts.len().max(right_parts.len()) {
        let left_part = *left_parts.get(index).unwrap_or(&0);
        let right_part = *right_parts.get(index).unwrap_or(&0);
        match left_part.cmp(&right_part) {
            std::cmp::Ordering::Equal => {}
            ordering => return ordering,
        }
    }
    std::cmp::Ordering::Equal
}

fn version_parts(value: &str) -> Vec<u64> {
    value
        .trim()
        .trim_start_matches('v')
        .split(['.', '-', '+'])
        .map(|part| {
            part.chars()
                .take_while(|character| character.is_ascii_digit())
                .collect::<String>()
                .parse::<u64>()
                .unwrap_or(0)
        })
        .collect()
}

fn safe_package_relative_path(field: &str, raw: &str) -> InfraResult<PathBuf> {
    let trimmed = raw.trim();
    let path = Path::new(trimmed);
    if trimmed.is_empty()
        || path.is_absolute()
        || looks_like_windows_rooted_path(trimmed)
        || trimmed.contains('\0')
        || trimmed
            .split(['/', '\\'])
            .any(|component| component.is_empty() || component == "." || component == "..")
    {
        return Err(InfraError::external(format!(
            "conversation adapter package {field} must be a relative path inside the package"
        )));
    }
    Ok(PathBuf::from(trimmed))
}

fn looks_like_windows_rooted_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    if path.starts_with("\\\\") || path.starts_with('\\') {
        return true;
    }
    bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic()
}

#[cfg(test)]
#[path = "package_tests.rs"]
mod tests;
