//! 门禁 1（目录与必需文件）与门禁 2（清单交叉一致性）。
//!
//! 这两道门禁只看「静态事实」：目录合法性、必需清单与入口文件是否存在、双清单
//! 的身份与版本是否一致。它们不打数据库、不写盘，因此在 `--dry-run` 下与正式
//! 执行走完全相同的判定。

use super::*;
use crate::backend::application::prelude::*;
use crate::backend::domain::ConversationAdapterRuntimeGateStatus;
use crate::backend::infrastructure::conversations::external_manifest::validate_adapter_entry_path;
use crate::backend::infrastructure::conversations::io_utils::resolve_command_path;
use crate::backend::infrastructure::conversations::{
    validate_conversation_adapter_package_dir, ConversationAdapterPackageValidationResult,
    PackageFileManifest, PACKAGE_MANIFEST_FILE_NAME,
};
use semver::Version;

/// 预检所需的环境事实。
pub struct WorkspaceValidationRequest<'a> {
    /// 受管根目录（`$ASSETIWEAVE_HOME/conversation-adapters`）。
    pub managed_root: &'a Path,
    /// 开发模式要求目录名等于 adapter id；用户模式传入外部路径时放开。
    pub enforce_directory_name: bool,
}

/// 通过门禁 1 与门禁 2 的工作区事实。
#[derive(Debug, Clone)]
pub struct ValidatedAdapterWorkspace {
    pub source_dir: PathBuf,
    /// 该适配器在受管目录中的规范位置（按清单 `id` 自动归位）。
    pub managed_dir: PathBuf,
    pub package_id: String,
    pub adapter_id: String,
    pub version: Version,
    pub content_hash: String,
    /// 与 [`Self::content_hash`] 同源派生的确定性文件清单。
    pub files: PackageFileManifest,
    pub validation: ConversationAdapterPackageValidationResult,
}

impl ValidatedAdapterWorkspace {
    pub fn version_text(&self) -> String {
        self.version.to_string()
    }
}

/// 执行门禁 1 与门禁 2。
pub fn validate_adapter_workspace(
    source_dir: &Path,
    request: &WorkspaceValidationRequest<'_>,
) -> AppResult<ValidatedAdapterWorkspace> {
    let source_dir = source_dir.canonicalize().map_err(|error| {
        package_invalid(format!(
            "resolve conversation adapter workspace failed ({}): {error}",
            source_dir.display()
        ))
    })?;
    if !source_dir.is_dir() {
        return Err(package_invalid(format!(
            "conversation adapter workspace is not a directory: {}",
            source_dir.display()
        )));
    }
    reject_managed_snapshot_source(&source_dir, request.managed_root)?;
    require_complete_package_structure(&source_dir)?;

    let validation = validate_conversation_adapter_package_dir(&source_dir).map_err(|error| {
        package_invalid(format!(
            "conversation adapter package is invalid ({}): {error}",
            source_dir.display()
        ))
    })?;
    let adapter_id = validation.adapter_validation.manifest.id.clone();
    check_declared_adapter_id(&validation, &adapter_id)?;
    let version = check_versions(&validation, &source_dir)?;
    check_entry_files(&validation, &source_dir)?;
    check_directory_name(&source_dir, &adapter_id, request.enforce_directory_name)?;
    let snapshot =
        crate::backend::infrastructure::conversations::snapshot_conversation_adapter_package(
            &source_dir,
        )
        .map_err(AppError::external)?;
    if snapshot.content_hash != validation.content_hash {
        return Err(package_invalid(format!(
            "conversation adapter workspace changed while it was being validated: {}",
            source_dir.display()
        )));
    }

    Ok(ValidatedAdapterWorkspace {
        managed_dir: request.managed_root.join(&adapter_id),
        source_dir,
        package_id: validation.manifest.package_id.clone(),
        adapter_id,
        version,
        content_hash: snapshot.content_hash,
        files: snapshot.manifest,
        validation,
    })
}

/// 拒绝把受管内部快照（`packages/<id>/versions/<rev>`）当作可编辑工作区。
fn reject_managed_snapshot_source(source_dir: &Path, managed_root: &Path) -> AppResult<()> {
    let Ok(packages_root) = managed_root.join("packages").canonicalize() else {
        return Ok(());
    };
    if source_dir.starts_with(&packages_root) {
        return Err(package_invalid(format!(
            "conversation adapter runtime snapshot cannot be promoted as a workspace: {}",
            source_dir.display()
        )));
    }
    Ok(())
}

/// 门禁 1：包结构必须完整。
///
/// 只传了 `conversation-adapter.json` 而缺少包清单时，给出补齐完整包结构的指引，
/// 而不是抛一个笼统的「文件不存在」。
fn require_complete_package_structure(source_dir: &Path) -> AppResult<()> {
    if source_dir.join(PACKAGE_MANIFEST_FILE_NAME).is_file() {
        return Ok(());
    }
    if source_dir.join("conversation-adapter.json").is_file() {
        return Err(package_invalid(format!(
            "conversation adapter workspace is missing {PACKAGE_MANIFEST_FILE_NAME}: {}; \
             pass a complete package directory containing both conversation-adapter-package.json \
             and conversation-adapter.json",
            source_dir.display()
        )));
    }
    Err(package_invalid(format!(
        "conversation adapter workspace is missing {PACKAGE_MANIFEST_FILE_NAME}: {}",
        source_dir.display()
    )))
}

/// 门禁 2：清单声明了 `adapter_id` 时必须等于适配器清单的 `id`。
fn check_declared_adapter_id(
    validation: &ConversationAdapterPackageValidationResult,
    adapter_id: &str,
) -> AppResult<()> {
    let Some(declared) = validation.manifest.adapter_id.as_deref() else {
        return Ok(());
    };
    let declared = declared.trim();
    if declared.is_empty() || declared == adapter_id {
        return Ok(());
    }
    Err(package_invalid(format!(
        "conversation adapter package adapter_id `{declared}` does not match adapter manifest id `{adapter_id}`"
    )))
}

/// 门禁 2：双清单版本必须合法且一致。
fn check_versions(
    validation: &ConversationAdapterPackageValidationResult,
    source_dir: &Path,
) -> AppResult<Version> {
    let package_version = parse_semver("package version", &validation.manifest.version)?;
    let adapter_version = parse_semver(
        "adapter manifest version",
        &validation.adapter_validation.manifest.version,
    )?;
    if package_version != adapter_version {
        return Err(package_invalid(format!(
            "conversation adapter package and adapter versions must match: {} != {} ({})",
            package_version,
            adapter_version,
            source_dir.display()
        )));
    }
    Ok(package_version)
}

fn parse_semver(field: &str, raw: &str) -> AppResult<Version> {
    Version::parse(raw.trim()).map_err(|error| {
        package_invalid(format!(
            "conversation adapter {field} must be SemVer: {error}"
        ))
    })
}

/// 门禁 1：入口脚本与清单声明的所有 Web 插件入口文件必须真实存在。
fn check_entry_files(
    validation: &ConversationAdapterPackageValidationResult,
    source_dir: &Path,
) -> AppResult<()> {
    if validation.adapter_validation.executable_hash.is_none() {
        return Err(package_invalid(format!(
            "conversation adapter entry script does not exist: {}",
            validation.adapter_validation.executable_path
        )));
    }
    for (label, entry) in web_plugin_entries(&validation.adapter_validation.manifest) {
        validate_adapter_entry_path(label, &entry)
            .map_err(|error| package_invalid(format!("{error} ({})", source_dir.display())))?;
        if !resolve_command_path(source_dir, &entry).is_file() {
            return Err(package_invalid(format!(
                "conversation adapter {label} does not exist: {}",
                source_dir.join(&entry).display()
            )));
        }
    }
    Ok(())
}

/// 门禁 2：开发模式要求仓库目录名等于 adapter id；用户模式外部路径按清单 id 归位。
fn check_directory_name(
    source_dir: &Path,
    adapter_id: &str,
    enforce_directory_name: bool,
) -> AppResult<()> {
    if !enforce_directory_name {
        return Ok(());
    }
    let directory_name = source_dir
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or_default();
    if directory_name == adapter_id {
        return Ok(());
    }
    Err(package_invalid(format!(
        "conversation adapter workspace directory must match adapter id: expected {adapter_id}, found {directory_name}"
    )))
}

/// 门禁 2：更新已有适配器时 `package_id` 不得漂移。
///
/// 需要先按 adapter id 查到已激活记录，因此由调用方在拿到清单后再补这道检查。
pub fn ensure_package_id_stable(
    candidate_package_id: &str,
    active_package: Option<&ConversationAdapterPackage>,
) -> AppResult<()> {
    let Some(active_package) = active_package else {
        return Ok(());
    };
    if active_package.package_id == candidate_package_id {
        return Ok(());
    }
    Err(package_invalid(format!(
        "conversation adapter package_id must not drift while upgrading: active package is `{}`, candidate declares `{candidate_package_id}`",
        active_package.package_id
    )))
}

/// 清单中所有 Web 插件入口（含运行时入口）。
pub fn web_plugin_entries(
    manifest: &crate::backend::infrastructure::conversations::types::ConversationAdapterManifest,
) -> Vec<(&'static str, String)> {
    let mut entries = Vec::new();
    if let Some(entry) = manifest.web_entry.as_deref() {
        entries.push(("web plugin entry", entry.to_string()));
    }
    if let Some(runtime) = manifest.web_runtime.as_ref() {
        entries.push(("web plugin runtime entry", runtime.entry.clone()));
    }
    if let Some(section) = manifest.web_plugin.as_ref() {
        if let Some(entry) = section.entry.as_deref() {
            entries.push(("web plugin entry", entry.to_string()));
        }
        if let Some(runtime) = section.runtime.as_ref() {
            entries.push(("web plugin runtime entry", runtime.entry.clone()));
        }
    }
    entries
}

/// 已激活快照的确定性清单；旧快照缺失时按空清单处理。
pub(crate) fn active_snapshot_manifest(dir: Option<&Path>) -> AppResult<PackageFileManifest> {
    match dir {
        Some(dir) => Ok(
            crate::backend::infrastructure::conversations::snapshot_conversation_adapter_package(
                dir,
            )
            .map_err(AppError::external)?
            .manifest,
        ),
        None => Ok(PackageFileManifest::new()),
    }
}

/// 「完全未变更」还要求运行时信任就绪：包行与适配器行的受信任哈希都必须指向
/// 这份有效快照，且安装目录就是即将复用的快照目录。
pub(crate) fn active_runtime_trusts_snapshot(
    package: Option<&ConversationAdapterPackage>,
    adapter: Option<&ConversationAdapter>,
    effective_package_hash: &str,
    effective_adapter_hash: &str,
    version_dir: &Path,
) -> bool {
    let package_matches = package.is_some_and(|package| {
        package.runtime_ready
            && package.runtime_gate_status == ConversationAdapterRuntimeGateStatus::Ready
            && package.trusted_package_hash.as_deref() == Some(effective_package_hash)
            && matches!(
                (
                    crate::backend::infrastructure::path_utils::expand_path(&package.install_dir)
                        .ok()
                        .and_then(|path| path.canonicalize().ok()),
                    version_dir.canonicalize().ok(),
                ),
                (Some(installed), Some(expected)) if installed == expected
            )
    });
    let adapter_matches = adapter.is_some_and(|adapter| {
        adapter.enabled && adapter.trusted_hash.as_deref() == Some(effective_adapter_hash)
    });
    package_matches && adapter_matches
}
