use crate::model::ConversationAdapterPackage;
use asset_core::contracts::{AppError, AppResult};
use chrono::Utc;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

use crate::service::ConversationsService;
use plugin_manager::ProgressReporter;

use crate::adapters::runner::{
    ConversationAdapterPackageInstallSourceKind, ConversationAdapterPackageInstallSpec,
};
use crate::model::{
    ConversationAdapterPackageOrigin, ConversationAdapterPackageRecordKind,
    ConversationAdapterRuntimeGateStatus, ConversationPackageUpdatePolicy,
};

const CONVERSATION_SCRIPT_SECURITY_NOTICE: &str =
    "Review remote conversation adapter package contents before installing; AssetIWeave registers the downloaded adapter package as trusted for local execution.";

pub use crate::adapters::conversation_adapter_installer_fetch::*;

/// Canonical package installer entry point. The installer core consumes the
/// version-neutral spec directly; legacy Script Catalog items only reverse-map
/// into this boundary in `install_conversation_adapter_package_from_item`.
pub async fn install_conversation_adapter_package_from_spec(
    service: &ConversationsService,
    spec: &ConversationAdapterPackageInstallSpec,
    dry_run: bool,
    catalog_url: Option<&str>,
) -> AppResult<Value> {
    install_conversation_adapter_package_from_spec_with_progress(
        service,
        spec,
        dry_run,
        catalog_url,
        ProgressReporter::none(),
    )
    .await
}

/// 与 [`install_conversation_adapter_package_from_spec`] 相同，但把
/// `plugin_manager::ArtifactInstaller` 的字节级进度桥接给调用方（任务流水线）。
pub async fn install_conversation_adapter_package_from_spec_with_progress(
    service: &ConversationsService,
    spec: &ConversationAdapterPackageInstallSpec,
    dry_run: bool,
    catalog_url: Option<&str>,
    progress: ProgressReporter,
) -> AppResult<Value> {
    let managed_root = service.kernel.config().conversation_adapter_dir();
    let version_dir = conversation_adapter_package_version_dir(&managed_root, spec)?;
    let package_manifest_path = version_dir.join(
        spec.package_manifest_file_name()
            .map_err(AppError::external)?,
    );
    let adapter_manifest_path =
        version_dir.join(spec.manifest_file_name().map_err(AppError::external)?);

    if dry_run {
        return Ok(json!({
            "dry_run": true,
            "installed": false,
            "package_id": spec.package_id(),
            "spec": spec,
            "install_path": version_dir,
            "package_manifest_path": package_manifest_path,
            "manifest_path": adapter_manifest_path,
            "security_notice": CONVERSATION_SCRIPT_SECURITY_NOTICE,
        }));
    }

    let expected_package_hash = spec
        .expected_package_hash
        .as_deref()
        .and_then(clean_non_empty_string);
    let expected_artifact_hash = spec
        .expected_artifact_hash
        .as_deref()
        .and_then(clean_non_empty_string);
    // 信任只能来自声明的校验和，或来自已按 sha256 校验过的制品压缩包；
    // 绝不允许用“刚写入磁盘的目录 hash”给 ManagedRelease 自签信任。
    let artifact_verified = spec.source.kind
        == ConversationAdapterPackageInstallSourceKind::ArtifactZip
        && expected_artifact_hash.is_some();
    if expected_package_hash.is_none() && !artifact_verified {
        return Err(AppError::Validation(format!(
            "conversation adapter package {} is missing an expected checksum; refusing to establish trust for a managed release",
            spec.id
        )));
    }

    let previous_package = service
        .load_conversation_adapter_package(spec.package_id())
        .await?;
    let installed = match install_conversation_adapter_package_files(
        &managed_root,
        spec,
        &version_dir,
        progress,
    )
    .await
    {
        Ok(installed) => installed,
        Err(error) => {
            if previous_package.is_none() {
                let error_message = error.to_string();
                persist_failed_conversation_adapter_package(
                    service,
                    spec,
                    &version_dir,
                    &error_message,
                )
                .await?;
            }
            return Err(error);
        }
    };

    let settings = service.kernel.app_settings_value();
    let preview = crate::adapters::runner::register_external_adapter_with_settings(
        crate::adapters::runner::ExternalAdapterRegisterParams {
            manifest_path: installed.validation.adapter_manifest_path.clone(),
            dry_run: false,
            yes: true,
        },
        &settings,
    )
    .await
    .map_err(AppError::external)?;
    let adapter = crate::adapters::runner::adapter_from_registration_preview(preview)
        .map_err(AppError::external)?;
    let now = Utc::now().to_rfc3339();
    let package = ConversationAdapterPackage {
        package_id: spec.package_id().to_string(),
        adapter_id: adapter.id.clone(),
        name: installed.validation.manifest.name.clone(),
        version: installed.validation.manifest.version.clone(),
        record_kind: spec.record_kind,
        install_dir: version_dir.to_string_lossy().to_string(),
        manifest_path: installed.validation.manifest_path.clone(),
        adapter_manifest_path: installed.validation.adapter_manifest_path.clone(),
        runtime_protocol: installed
            .validation
            .manifest
            .runtime
            .protocol
            .as_str()
            .to_string(),
        runtime_ready: true,
        origin: ConversationAdapterPackageOrigin::ManagedRelease,
        source_url: Some(spec.source.url.clone()),
        git_ref: spec.source.branch.clone(),
        git_commit: None,
        catalog_url: catalog_url.and_then(clean_non_empty_string),
        update_policy: ConversationPackageUpdatePolicy::Manual,
        latest_version: Some(spec.version.clone()),
        last_checked_at: Some(now.clone()),
        runtime_gate_status: ConversationAdapterRuntimeGateStatus::Ready,
        runtime_validated_at: Some(now.clone()),
        installed_content_hash: Some(installed.validation.content_hash.clone()),
        trusted_package_hash: Some(expected_package_hash.clone().unwrap_or_else(|| {
            // 制品压缩包已按目录声明的 sha256 校验，信任链条成立；
            // 其余 ManagedRelease 缺少声明校验和时已在入口处拒绝。
            installed.validation.content_hash.clone()
        })),
        error_message: None,
        created_at: previous_package
            .as_ref()
            .map(|package| package.created_at.clone())
            .unwrap_or_else(|| now.clone()),
        updated_at: now,
    };
    let version = crate::model::ConversationAdapterPackageVersion {
        package_id: package.package_id.clone(),
        version: package.version.clone(),
        install_dir: package.install_dir.clone(),
        artifact_hash: spec
            .expected_artifact_hash
            .as_deref()
            .and_then(clean_non_empty_string),
        content_hash: installed.validation.content_hash.clone(),
        runtime_gate_status: ConversationAdapterRuntimeGateStatus::Ready,
        installed_at: package.updated_at.clone(),
    };
    let pool = service.kernel.pool().clone();
    let activation =
        crate::sync::conversation_storage::activate_package(&pool, &adapter, &package, &version)
            .await;
    if let Err(error) = activation {
        if installed.created_version_dir {
            let _ = fs::remove_dir_all(&version_dir);
        }
        if previous_package.is_none() {
            let error_message = error.to_string();
            persist_failed_conversation_adapter_package(
                service,
                spec,
                &version_dir,
                &error_message,
            )
            .await?;
        }
        return Err(error);
    }

    Ok(json!({
        "dry_run": false,
        "installed": true,
        "package_id": spec.package_id(),
        "spec": spec,
        "install_path": version_dir,
        "package_manifest_path": installed.validation.manifest_path,
        "manifest_path": installed.validation.adapter_manifest_path,
        "package": package,
        "adapter": adapter,
        "validation": installed.validation,
        "security_notice": CONVERSATION_SCRIPT_SECURITY_NOTICE,
    }))
}

async fn persist_failed_conversation_adapter_package(
    service: &ConversationsService,
    spec: &ConversationAdapterPackageInstallSpec,
    current_dir: &Path,
    error: &str,
) -> AppResult<()> {
    let now = Utc::now().to_rfc3339();
    let package = ConversationAdapterPackage {
        package_id: spec.package_id().to_string(),
        adapter_id: spec.adapter_key().to_string(),
        name: spec.name.clone(),
        version: spec.version.clone(),
        record_kind: spec.record_kind,
        install_dir: current_dir.to_string_lossy().to_string(),
        manifest_path: current_dir
            .join(
                spec.package_manifest_file_name()
                    .map_err(AppError::external)?,
            )
            .to_string_lossy()
            .to_string(),
        adapter_manifest_path: current_dir
            .join(spec.manifest_file_name().map_err(AppError::external)?)
            .to_string_lossy()
            .to_string(),
        runtime_protocol: "stdio-ndjson-v1".to_string(),
        runtime_ready: false,
        origin: ConversationAdapterPackageOrigin::ManagedRelease,
        source_url: Some(spec.source.url.clone()),
        git_ref: spec.source.branch.clone(),
        git_commit: None,
        catalog_url: None,
        update_policy: ConversationPackageUpdatePolicy::Manual,
        latest_version: Some(spec.version.clone()),
        last_checked_at: Some(now.clone()),
        runtime_gate_status: ConversationAdapterRuntimeGateStatus::ManifestInvalid,
        runtime_validated_at: Some(now.clone()),
        installed_content_hash: None,
        trusted_package_hash: spec
            .expected_package_hash
            .as_deref()
            .and_then(clean_non_empty_string),
        error_message: Some(error.to_string()),
        created_at: now.clone(),
        updated_at: now,
    };
    service.save_conversation_adapter_package(&package).await
}

pub fn validate_installed_package_for_spec(
    spec: &ConversationAdapterPackageInstallSpec,
    validation: &crate::adapters::runner::ConversationAdapterPackageValidationResult,
) -> AppResult<()> {
    if validation.manifest.package_id != spec.package_id() {
        return Err(AppError::Validation(format!(
            "installed package id {} does not match install package id {}",
            validation.manifest.package_id,
            spec.package_id()
        )));
    }
    if validation.manifest.version != spec.version {
        return Err(AppError::Validation(format!(
            "installed package version {} does not match install package version {}",
            validation.manifest.version, spec.version
        )));
    }
    if validation.manifest.record_kind != spec.record_kind {
        return Err(AppError::Validation(format!(
            "installed package record kind does not match install spec: {}",
            spec.id
        )));
    }
    if !matches!(
        validation.manifest.runtime.protocol,
        crate::adapters::runner::ConversationAdapterPackageRuntimeProtocol::StdioNdjsonV1
            | crate::adapters::runner::ConversationAdapterPackageRuntimeProtocol::EmbeddedJs
    ) {
        return Err(AppError::Validation(format!(
            "conversation adapter package {} only supports stdio-ndjson-v1 or embedded-js in this release",
            spec.id
        )));
    }
    validate_installed_manifest_for_spec(spec, &validation.adapter_validation)?;
    if let Some(expected) = spec
        .expected_package_hash
        .as_deref()
        .and_then(clean_non_empty_string)
    {
        if validation.content_hash != expected {
            return Err(AppError::Validation(format!(
                "conversation adapter package {} content hash mismatch",
                spec.id
            )));
        }
    }
    Ok(())
}

fn validate_installed_manifest_for_spec(
    spec: &ConversationAdapterPackageInstallSpec,
    validation: &crate::adapters::runner::ExternalAdapterValidationResult,
) -> AppResult<()> {
    if validation.manifest.id != spec.adapter_key() {
        return Err(AppError::Validation(format!(
            "installed adapter id {} does not match install adapter id {}",
            validation.manifest.id,
            spec.adapter_key()
        )));
    }
    if !validation
        .manifest
        .capabilities
        .iter()
        .any(|capability| capability == "read_session")
    {
        return Err(AppError::Validation(format!(
            "conversation adapter package {} must declare read_session",
            spec.id
        )));
    }
    if spec.record_kind == ConversationAdapterPackageRecordKind::Web
        && !validation
            .manifest
            .capabilities
            .iter()
            .any(|capability| capability == "web_records")
    {
        return Err(AppError::Validation(format!(
            "web conversation adapter package {} must declare web_records",
            spec.id
        )));
    }
    if let Some(expected) = spec
        .expected_content_hash
        .as_deref()
        .and_then(clean_non_empty_string)
    {
        if validation.content_hash != expected {
            return Err(AppError::Validation(format!(
                "conversation adapter {} content hash mismatch",
                spec.id
            )));
        }
    }
    Ok(())
}

fn conversation_adapter_package_dir(
    managed_root: &Path,
    spec: &ConversationAdapterPackageInstallSpec,
) -> PathBuf {
    managed_root.join("packages").join(spec.package_id())
}

fn conversation_adapter_package_version_dir(
    managed_root: &Path,
    spec: &ConversationAdapterPackageInstallSpec,
) -> AppResult<PathBuf> {
    Ok(conversation_adapter_package_dir(managed_root, spec)
        .join("versions")
        .join(validated_package_version(&spec.version)?))
}

fn validated_package_version(value: &str) -> AppResult<String> {
    semver::Version::parse(value.trim())
        .map(|version| version.to_string())
        .map_err(|error| {
            AppError::Validation(format!(
                "conversation adapter package version must be SemVer: {error}"
            ))
        })
}

#[allow(dead_code)]
pub fn conversation_adapter_package_prepared_dir(
    managed_root: &Path,
    spec: &ConversationAdapterPackageInstallSpec,
) -> PathBuf {
    conversation_adapter_package_dir(managed_root, spec)
        .join("prepared")
        .join(short_uuid())
}

pub fn conversation_script_staging_dir(
    managed_root: &Path,
    spec: &ConversationAdapterPackageInstallSpec,
) -> PathBuf {
    managed_root.join("staging").join(format!(
        "{}-{}",
        asset_core::contracts::utils::slug_path_segment(spec.package_id()),
        short_uuid()
    ))
}

pub fn clean_non_empty_string(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

pub fn clean_catalog_subpath(value: &str) -> Option<String> {
    let mut parts = Vec::new();
    for part in value.trim().trim_matches('/').split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." || part == ".git" || part.contains('\\') || part.contains(':') {
            return None;
        }
        parts.push(part);
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

fn short_uuid() -> String {
    Uuid::new_v4().to_string()[..8].to_string()
}
