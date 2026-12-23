use crate::model::{ConversationAdapter, ConversationAdapterPackage};
use asset_core::contracts::{AppError, AppResult};
use serde_json::Value;
use uuid::Uuid;

use super::types::*;
use crate::adapters::conversation_adapter_installer;
use crate::model::{ConversationAdapterPackageOrigin, ConversationAdapterRuntimeGateStatus};
use crate::service::ConversationsService;
use chrono::Utc;
use std::path::{Path, PathBuf};

pub fn classify_runtime_gate_error(
    _install_dir: &Path,
    error: &str,
) -> ConversationAdapterRuntimeGateStatus {
    if error.contains("hash mismatch") || error.contains("no trusted hash") {
        ConversationAdapterRuntimeGateStatus::HashMismatch
    } else if error.contains("requires AssetIWeave core") {
        ConversationAdapterRuntimeGateStatus::CoreIncompatible
    } else if error.contains("root is not a directory")
        || error.contains("runtime is not registered")
    {
        ConversationAdapterRuntimeGateStatus::RuntimeMissing
    } else {
        ConversationAdapterRuntimeGateStatus::ManifestInvalid
    }
}

pub fn validate_managed_package_delete_target(
    managed_root: &Path,
    package_id: &str,
    install_dir: &Path,
) -> AppResult<PathBuf> {
    let package_id = package_id.trim();
    let package_id_path = Path::new(package_id);
    if package_id.is_empty()
        || package_id == "."
        || package_id == ".."
        || package_id_path.components().count() != 1
        || !matches!(
            package_id_path.components().next(),
            Some(std::path::Component::Normal(_))
        )
    {
        return Err(AppError::Validation(format!(
            "conversation adapter package id is not a safe path segment: {package_id}"
        )));
    }

    let packages_root = managed_root.join("packages");
    if !install_dir.exists() || !install_dir.starts_with(&packages_root) {
        return Err(AppError::Validation(format!(
            "conversation adapter package delete target does not exist in the managed library: {}",
            install_dir.display()
        )));
    }

    let canonical_packages_root = packages_root
        .canonicalize()
        .map_err(|error| {
            format!(
                "resolve managed conversation adapter packages root failed ({}): {error}",
                packages_root.display()
            )
        })
        .map_err(AppError::external)?;
    let canonical_install_dir = install_dir
        .canonicalize()
        .map_err(|error| {
            format!(
                "resolve conversation adapter package install directory failed ({}): {error}",
                install_dir.display()
            )
        })
        .map_err(AppError::external)?;
    let relative_install = canonical_install_dir
        .strip_prefix(&canonical_packages_root)
        .map_err(|_| {
            format!(
                "conversation adapter package install directory escapes the managed library: {}",
                install_dir.display()
            )
        })
        .map_err(AppError::external)?;
    let package_segment = relative_install
        .components()
        .next()
        .and_then(|component| match component {
            std::path::Component::Normal(value) => Some(value),
            _ => None,
        })
        .ok_or_else(|| {
            "conversation adapter package install directory has no package root".to_string()
        })
        .map_err(AppError::external)?;
    let package_root = packages_root.join(package_segment);
    let canonical_package_root = package_root
        .canonicalize()
        .map_err(|error| {
            format!(
                "resolve managed conversation adapter package root failed ({}): {error}",
                package_root.display()
            )
        })
        .map_err(AppError::external)?;
    if canonical_package_root.parent() != Some(canonical_packages_root.as_path())
        || canonical_install_dir == canonical_package_root
        || !canonical_install_dir.starts_with(&canonical_package_root)
    {
        return Err(AppError::Validation(format!(
            "conversation adapter package root escapes the managed library: {}",
            package_root.display()
        )));
    }

    Ok(package_root)
}

pub fn validate_managed_package_version_delete_target(
    managed_root: &Path,
    package_id: &str,
    version: &str,
    install_dir: &Path,
) -> AppResult<PathBuf> {
    let version = validated_package_version(version)?;
    let package_root =
        validate_managed_package_delete_target(managed_root, package_id, install_dir)?;
    let expected = package_root.join("versions").join(version);
    let canonical_expected = expected
        .canonicalize()
        .map_err(|error| format!("resolve managed package version directory failed: {error}"))
        .map_err(AppError::external)?;
    let canonical_install = install_dir.canonicalize().map_err(AppError::external)?;
    if canonical_install != canonical_expected {
        return Err(AppError::Validation("conversation adapter version delete target is not the requested managed version directory".to_string()));
    }
    Ok(canonical_install)
}

#[allow(dead_code)]
pub async fn install_conversation_adapter_package_from_item(
    service: &ConversationsService,
    item: &ConversationScriptCatalogItem,
    dry_run: bool,
    catalog_url: Option<&str>,
) -> AppResult<Value> {
    install_conversation_adapter_package_from_item_with_progress(
        service,
        item,
        dry_run,
        catalog_url,
        plugin_manager::ProgressReporter::none(),
    )
    .await
}

pub async fn install_conversation_adapter_package_from_item_with_progress(
    service: &ConversationsService,
    item: &ConversationScriptCatalogItem,
    dry_run: bool,
    catalog_url: Option<&str>,
    progress: plugin_manager::ProgressReporter,
) -> AppResult<Value> {
    let spec = item.to_install_spec();
    conversation_adapter_installer::install_conversation_adapter_package_from_spec_with_progress(
        service,
        &spec,
        dry_run,
        catalog_url,
        progress,
    )
    .await
}

pub fn conversation_catalog_manifest_path(
    package: Option<&ConversationAdapterPackage>,
    adapter: Option<&ConversationAdapter>,
    install_path: Option<&str>,
    manifest_file: Option<&str>,
) -> Option<String> {
    package
        .map(|package| package.adapter_manifest_path.clone())
        .or_else(|| adapter.and_then(|adapter| adapter.manifest_path.clone()))
        .or_else(|| {
            install_path.map(|install_path| {
                format!(
                    "{}/{}",
                    install_path.trim_end_matches(['/', '\\']),
                    manifest_file
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .unwrap_or("conversation-adapter.json")
                )
            })
        })
}

/// Whether an adapter row currently carries a trust grant that allows execution.
///
/// #195：`untrusted` 只是受管目录的磁盘观测；`changed` 表示受信任内容已漂移。
/// 两者都不能运行，只有显式晋升/安装/注册写入的 `trusted`（以及承载历史语义的
/// `built_in`）才可以。
pub fn adapter_has_runtime_trust(adapter: &ConversationAdapter) -> bool {
    matches!(
        adapter.trust_state,
        crate::model::ConversationAdapterTrustState::Trusted
            | crate::model::ConversationAdapterTrustState::BuiltIn
    )
}

pub fn package_origin_label(origin: ConversationAdapterPackageOrigin) -> &'static str {
    match origin {
        ConversationAdapterPackageOrigin::BuiltIn => "built_in",
        ConversationAdapterPackageOrigin::ManagedRelease => "managed_release",
        ConversationAdapterPackageOrigin::LocalDirectory => "local_directory",
        ConversationAdapterPackageOrigin::GitRef => "git_ref",
        ConversationAdapterPackageOrigin::LegacyExternal => "legacy_external",
        ConversationAdapterPackageOrigin::DevOverride => "dev_override",
    }
}

pub fn conversation_adapter_package_status(
    installed: bool,
    package: Option<&ConversationAdapterPackage>,
    update_available: bool,
    ahead_of_release: bool,
    runtime_ready: bool,
    adapter: Option<&ConversationAdapter>,
) -> String {
    if !installed {
        return "not_installed".to_string();
    }
    if let Some(package) = package {
        if package.origin == ConversationAdapterPackageOrigin::ManagedRelease && adapter.is_none() {
            return "uninstalled".to_string();
        }
        if !package.runtime_ready {
            return match package.runtime_gate_status {
                ConversationAdapterRuntimeGateStatus::RuntimeMissing => "runtime_missing",
                ConversationAdapterRuntimeGateStatus::HashMismatch => "hash_mismatch",
                ConversationAdapterRuntimeGateStatus::ManifestInvalid => "manifest_invalid",
                ConversationAdapterRuntimeGateStatus::CoreIncompatible => "core_incompatible",
                ConversationAdapterRuntimeGateStatus::Ready => "verification_failed",
            }
            .to_string();
        }
        // Git 来源是显式跟踪本地文件的来源，标签优先于更新态。
        // `dev_override` 已不再产生（#199），只为尚未迁移的遗留行保留读兼容标签。
        match package.origin {
            ConversationAdapterPackageOrigin::DevOverride => return "dev_override".to_string(),
            ConversationAdapterPackageOrigin::GitRef => return "git_registered".to_string(),
            _ => {}
        }
        // 本地目录与内置来源不再吞掉更新态：待晋升的本地变更优先于来源标签。
        if update_available {
            return "update_available".to_string();
        }
        match package.origin {
            ConversationAdapterPackageOrigin::LocalDirectory => {
                return "local_registered".to_string()
            }
            ConversationAdapterPackageOrigin::BuiltIn => return "built_in".to_string(),
            _ => {}
        }
    } else if let Some(adapter) = adapter {
        // #195：受管目录里被发现的包只是「观测到的磁盘内容」，显式注册/晋升前
        // 不具备信任，也就不可运行。这里给出「未安装」口径，让界面继续提供
        // 注册/安装入口，而不是把一个未受信任的包显示成已安装。
        if adapter.trust_state == crate::model::ConversationAdapterTrustState::Untrusted {
            if update_available {
                return "update_available".to_string();
            }
            return "uninstalled".to_string();
        }
        if adapter.trust_state == crate::model::ConversationAdapterTrustState::BuiltIn {
            if !runtime_ready {
                return "uninstalled".to_string();
            }
            if update_available {
                return "update_available".to_string();
            }
            return "built_in".to_string();
        }
        return "legacy_installed".to_string();
    }
    if update_available {
        return "update_available".to_string();
    }
    if ahead_of_release {
        return "ahead_of_release".to_string();
    }
    if runtime_ready {
        "installed".to_string()
    } else {
        "verification_failed".to_string()
    }
}

pub fn format_package_not_ready_error(package: &ConversationAdapterPackage) -> String {
    format!(
        "conversation adapter package runtime is not ready: {}{}",
        package.package_id,
        package
            .error_message
            .as_deref()
            .map(|message| format!(": {message}"))
            .unwrap_or_default()
    )
}

pub fn validated_package_version(value: &str) -> AppResult<String> {
    semver::Version::parse(value.trim())
        .map(|version| version.to_string())
        .map_err(|error| {
            AppError::Validation(format!(
                "conversation adapter package version must be SemVer: {error}"
            ))
        })
}

pub fn parse_github_catalog_location(
    source: &ConversationScriptCatalogSource,
) -> AppResult<GitHubCatalogLocation> {
    if source.kind != ConversationScriptCatalogSourceKind::Github {
        return Err(AppError::Validation(
            "conversation adapter package source must be github".to_string(),
        ));
    }
    let trimmed = source
        .url
        .trim()
        .split('#')
        .next()
        .unwrap_or_default()
        .split('?')
        .next()
        .unwrap_or_default()
        .trim_end_matches('/');
    let path = trimmed
        .strip_prefix("https://github.com/")
        .ok_or_else(|| {
            "conversation adapter package source only supports https://github.com URLs".to_string()
        })
        .map_err(AppError::external)?;
    let parts = path.split('/').collect::<Vec<_>>();
    if parts.len() < 2 || parts[0].is_empty() || parts[1].is_empty() {
        return Err(AppError::Validation(
            "GitHub URL must include owner and repository".to_string(),
        ));
    }

    let owner = parts[0];
    let repo = parts[1].trim_end_matches(".git");
    if repo.is_empty() {
        return Err(AppError::Validation(
            "GitHub URL must include repository name".to_string(),
        ));
    }

    let mut branch = source.branch.as_deref().and_then(clean_non_empty_string);
    let mut source_path = source.path.as_deref().and_then(clean_catalog_subpath);
    if source_path.is_none() && parts.len() >= 4 && matches!(parts[2], "tree" | "blob") {
        branch = branch.or_else(|| clean_non_empty_string(parts[3]));
        if parts.len() > 4 {
            source_path = clean_catalog_subpath(&parts[4..].join("/"));
        }
    }

    Ok(GitHubCatalogLocation {
        repo_url: format!("https://github.com/{owner}/{repo}.git"),
        branch,
        path: source_path,
    })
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

pub fn clean_relative_file_name(value: &str) -> AppResult<String> {
    let trimmed = value.trim().trim_matches('/');
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains(':')
    {
        return Err(AppError::Validation(format!(
            "manifest_file must be a file name: {value}"
        )));
    }
    Ok(trimmed.to_string())
}

pub fn short_uuid() -> String {
    Uuid::new_v4().to_string()[..8].to_string()
}

pub fn replacement_manifest_path(install_dir: &str, previous_path: &str, fallback: &str) -> String {
    let file_name = Path::new(previous_path)
        .file_name()
        .and_then(|value| value.to_str())
        .filter(|value| !value.is_empty())
        .unwrap_or(fallback);
    Path::new(install_dir)
        .join(file_name)
        .to_string_lossy()
        .to_string()
}

pub fn package_for_uninstalled_replacement(
    package: &ConversationAdapterPackage,
    replacement: &crate::model::ConversationAdapterPackageVersion,
) -> ConversationAdapterPackage {
    let mut replacement_package = package.clone();
    replacement_package.version = replacement.version.clone();
    replacement_package.install_dir = replacement.install_dir.clone();
    replacement_package.manifest_path = replacement_manifest_path(
        &replacement.install_dir,
        &package.manifest_path,
        "conversation-adapter-package.json",
    );
    replacement_package.adapter_manifest_path = replacement_manifest_path(
        &replacement.install_dir,
        &package.adapter_manifest_path,
        "conversation-adapter.json",
    );
    replacement_package.installed_content_hash = Some(replacement.content_hash.clone());
    replacement_package.trusted_package_hash = Some(replacement.content_hash.clone());
    replacement_package.updated_at = Utc::now().to_rfc3339();
    replacement_package
}
