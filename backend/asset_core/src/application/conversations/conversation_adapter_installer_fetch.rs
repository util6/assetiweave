//! conversation.adapter 市场写路径（安装/升级）的取值与落盘适配层。
//!
//! #340 之后，下载 / SHA-256 校验 / 解压 / 原子替换全部收敛到
//! `plugin_manager::ArtifactInstaller`——全仓唯一实现。本文件只保留**业务适配**：
//!
//! 1. GitHub 源码 `git clone`（无制品压缩包，因此不走 ArtifactInstaller）；
//! 2. `ArtifactZip` 交给 [`ArtifactInstaller`]，用 verifier 把「包根必须存在」这一
//!    业务约束注入到提交前的暂存校验里；
//! 3. 包清单 / 适配器身份校验、单一包根归一、version 目录不可变语义。
//!
//! 磁盘布局、暂存清理与失败回滚语义由 `plugin_manager` 的
//! `StagingDir` + 原子 swap 负责：失败时旧版本原样保留，暂存目录不留痕。

use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use plugin_manager::{
    ArtifactFormat, ArtifactInstaller, ArtifactSource, ArtifactSpec, ProgressReporter,
};

use crate::backend::application::prelude::*;
use crate::backend::infrastructure::conversations::{
    ConversationAdapterPackageInstallSourceKind, ConversationAdapterPackageInstallSpec,
};
use crate::backend::infrastructure::extensions::DomainPackageSystem;

use super::conversation_adapter_installer::{
    clean_catalog_subpath, clean_non_empty_string, conversation_script_staging_dir,
    validate_installed_package_for_spec,
};

pub struct GitHubInstallLocation {
    pub repo_url: String,
    pub branch: Option<String>,
    pub path: Option<String>,
}

impl GitHubInstallLocation {
    pub fn source_dir(&self, staging_dir: &Path) -> PathBuf {
        self.path
            .as_deref()
            .map(|path| staging_dir.join(path))
            .unwrap_or_else(|| staging_dir.to_path_buf())
    }
}

pub struct InstalledConversationAdapterPackage {
    pub validation:
        crate::backend::infrastructure::conversations::ConversationAdapterPackageValidationResult,
    pub created_version_dir: bool,
}

/// 把一个安装制品放进 `version_dir`，返回业务校验结果。
///
/// `progress` 会被原样桥接到 `ArtifactInstaller` 的字节级进度；调用方负责把它
/// 节流后写进任务流水线的阶段进度（见 `conversation_adapter_install_pipeline`）。
pub async fn install_conversation_adapter_package_files(
    managed_root: &Path,
    spec: &ConversationAdapterPackageInstallSpec,
    version_dir: &Path,
    progress: ProgressReporter,
) -> AppResult<InstalledConversationAdapterPackage> {
    let staging_dir = conversation_script_staging_dir(managed_root, spec);
    let install_result = match spec.source.kind {
        ConversationAdapterPackageInstallSourceKind::Github => {
            install_from_github(spec, &staging_dir, version_dir).await
        }
        ConversationAdapterPackageInstallSourceKind::ArtifactZip => {
            install_from_artifact_zip(spec, version_dir, progress).await
        }
        ConversationAdapterPackageInstallSourceKind::LocalDirectory => Err(AppError::Validation(
            "local registered packages cannot be installed from Catalog".to_string(),
        )),
    };

    // git clone 的暂存；ArtifactInstaller 自己的 `.plugin-install-staging` 由其
    // 内部 StagingDir 保证删除，这里只兜底清理遗留目录。
    let _ = fs::remove_dir_all(&staging_dir);
    install_result
}

async fn install_from_github(
    spec: &ConversationAdapterPackageInstallSpec,
    staging_dir: &Path,
    version_dir: &Path,
) -> AppResult<InstalledConversationAdapterPackage> {
    let location = parse_github_install_source(&spec.source)?;
    clone_github_catalog_source(&location, staging_dir).await?;
    let source_dir = location.source_dir(staging_dir);
    validate_package_layout(spec, &source_dir)?;
    let staged_validation =
        crate::backend::infrastructure::conversations::validate_conversation_adapter_package_dir(
            &source_dir,
        )
        .map_err(AppError::external)?;
    validate_installed_package_for_spec(spec, &staged_validation)?;

    if version_dir.exists() {
        let existing =
            crate::backend::infrastructure::conversations::validate_conversation_adapter_package_dir(
                version_dir,
            )
            .map_err(AppError::external)?;
        validate_installed_package_for_spec(spec, &existing)?;
        if existing.content_hash != staged_validation.content_hash {
            return Err(immutable_version_error(spec));
        }
        return Ok(InstalledConversationAdapterPackage {
            validation: existing,
            created_version_dir: false,
        });
    }

    let parent = version_dir.parent().ok_or_else(|| {
        AppError::Validation("conversation adapter version directory has no parent".to_string())
    })?;
    fs::create_dir_all(parent).map_err(|error| AppError::Storage(error.to_string()))?;
    // staging 与 versions 同属受管根，同一文件系统，rename 即原子上屏。
    fs::rename(&source_dir, version_dir).map_err(|error| AppError::Storage(error.to_string()))?;

    let final_validation =
        crate::backend::infrastructure::conversations::validate_conversation_adapter_package_dir(
            version_dir,
        )
        .map_err(AppError::external)
        .and_then(|validation| {
            validate_installed_package_for_spec(spec, &validation)?;
            Ok(validation)
        });
    match final_validation {
        Ok(validation) => Ok(InstalledConversationAdapterPackage {
            validation,
            created_version_dir: true,
        }),
        Err(error) => {
            let _ = fs::remove_dir_all(version_dir);
            Err(error)
        }
    }
}

async fn install_from_artifact_zip(
    spec: &ConversationAdapterPackageInstallSpec,
    version_dir: &Path,
    progress: ProgressReporter,
) -> AppResult<InstalledConversationAdapterPackage> {
    if spec.source.url.trim().starts_with("http://") {
        return Err(AppError::Validation(
            "conversation adapter package artifacts require HTTPS".to_string(),
        ));
    }
    let expected_hash = spec
        .expected_artifact_hash
        .as_deref()
        .and_then(clean_non_empty_string)
        .ok_or_else(|| {
            AppError::Validation(
                "conversation adapter package artifact sha256 is required".to_string(),
            )
        })?;
    let manifest_name = spec
        .package_manifest_file_name()
        .map_err(AppError::external)?;
    let verifier_manifest = manifest_name.clone();

    let mut artifact_spec = ArtifactSpec::new(
        ArtifactSource::parse(&spec.source.url),
        ArtifactFormat::Zip,
        expected_hash,
    )
    .with_verifier(move |payload: &Path| verify_package_root(payload, &verifier_manifest));
    if let Some(size) = spec.artifact_size {
        artifact_spec = artifact_spec.with_size(size);
    }

    // 已存在同名 version 目录：装到同父级的临时目录后再比对内容哈希，绝不原地覆盖
    // 已发布版本（不可变语义）。
    if version_dir.exists() {
        let existing =
            crate::backend::infrastructure::conversations::validate_conversation_adapter_package_dir(
                version_dir,
            )
            .map_err(AppError::external)?;
        validate_installed_package_for_spec(spec, &existing)?;
        let incoming = incoming_version_dir(version_dir);
        run_installer_offload(artifact_spec, incoming.clone(), progress).await?;
        let staged = normalize_and_validate(spec, &incoming, &manifest_name);
        let _ = fs::remove_dir_all(&incoming);
        let staged = staged?;
        if staged.content_hash != existing.content_hash {
            return Err(immutable_version_error(spec));
        }
        return Ok(InstalledConversationAdapterPackage {
            validation: existing,
            created_version_dir: false,
        });
    }

    run_installer_offload(artifact_spec, version_dir.to_path_buf(), progress).await?;
    match normalize_and_validate(spec, version_dir, &manifest_name) {
        Ok(validation) => Ok(InstalledConversationAdapterPackage {
            validation,
            created_version_dir: true,
        }),
        Err(error) => {
            let _ = fs::remove_dir_all(version_dir);
            Err(error)
        }
    }
}

fn normalize_and_validate(
    spec: &ConversationAdapterPackageInstallSpec,
    version_dir: &Path,
    manifest_name: &str,
) -> AppResult<
    crate::backend::infrastructure::conversations::ConversationAdapterPackageValidationResult,
> {
    normalize_single_package_root(version_dir, manifest_name)?;
    validate_package_layout(spec, version_dir)?;
    let validation =
        crate::backend::infrastructure::conversations::validate_conversation_adapter_package_dir(
            version_dir,
        )
        .map_err(AppError::external)?;
    validate_installed_package_for_spec(spec, &validation)?;
    Ok(validation)
}

/// 在阻塞线程里跑 `ArtifactInstaller::install`。
///
/// `install` 的 future 会持有 `tar::Archive`（内含 `Cell`），因此不是 `Send`，无法
/// 直接放进 `spawn_pipeline_task` 的 `Send` future。这里用一个 current-thread
/// runtime 把它封在 `spawn_blocking` 内，对外只暴露可 `Send` 的 JoinHandle。
/// 注意：任务取消无法中断已在阻塞线程内进行的安装，但 `StagingDir` 会清理暂存且旧版本保持可用。
async fn run_installer_offload(
    spec: ArtifactSpec,
    target: PathBuf,
    progress: ProgressReporter,
) -> AppResult<plugin_manager::InstalledArtifact> {
    tokio::task::spawn_blocking(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(AppError::external)?;
        runtime.block_on(async {
            let installer = ArtifactInstaller::with_defaults().map_err(AppError::external)?;
            installer
                .install(&spec, &target, progress)
                .await
                .map_err(AppError::external)
        })
    })
    .await
    .map_err(AppError::external)?
}

/// 校验一个已落盘目录：包清单存在，且内核解析出的 package_id / version 与 spec 一致。
fn validate_package_layout(
    spec: &ConversationAdapterPackageInstallSpec,
    dir: &Path,
) -> AppResult<()> {
    let manifest = spec
        .package_manifest_file_name()
        .map_err(AppError::external)?;
    if !dir.join(&manifest).is_file() {
        return Err(AppError::Validation(format!(
            "conversation adapter package source does not contain {manifest}: {}",
            dir.display()
        )));
    }
    let identity = crate::backend::infrastructure::conversations::ConversationAdapterPackageSystem
        .inspect(dir)
        .map_err(AppError::from)?;
    let expected_version = semver::Version::parse(spec.version.trim())
        .map_err(|error| AppError::Validation(error.to_string()))?;
    if identity.identity.package_id != spec.package_id()
        || identity.identity.version != expected_version
    {
        return Err(AppError::Validation(
            "conversation adapter kernel identity differs from install spec".to_string(),
        ));
    }
    Ok(())
}

/// verifier：提交前确认暂存载荷里存在唯一包根（顶层或单一子目录）。
fn verify_package_root(payload: &Path, manifest: &str) -> Result<(), String> {
    if payload.join(manifest).is_file() {
        return Ok(());
    }
    match single_package_root(payload, manifest) {
        Ok(Some(_)) => Ok(()),
        Ok(None) => Err(format!(
            "conversation adapter package artifact must contain {manifest} at its root"
        )),
        Err(reason) => Err(reason),
    }
}

/// `zip` 制品可能带一层包根目录。提交后若顶层没有清单，就把唯一子包根上提一层。
fn normalize_single_package_root(dir: &Path, manifest: &str) -> AppResult<()> {
    if dir.join(manifest).is_file() {
        return Ok(());
    }
    let Some(root) = single_package_root(dir, manifest).map_err(AppError::Validation)? else {
        return Err(AppError::Validation(format!(
            "conversation adapter package artifact must contain {manifest} at its root or in exactly one package root"
        )));
    };
    let entries = fs::read_dir(&root)
        .map_err(|error| AppError::Storage(error.to_string()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| AppError::Storage(error.to_string()))?;
    for entry in entries {
        let destination = dir.join(entry.file_name());
        fs::rename(entry.path(), destination)
            .map_err(|error| AppError::Storage(error.to_string()))?;
    }
    fs::remove_dir_all(&root).map_err(|error| AppError::Storage(error.to_string()))?;
    Ok(())
}

fn single_package_root(dir: &Path, manifest: &str) -> Result<Option<PathBuf>, String> {
    let entries = fs::read_dir(dir).map_err(|error| error.to_string())?;
    let mut roots = Vec::new();
    for entry in entries {
        let path = entry.map_err(|error| error.to_string())?.path();
        if path.is_dir() && path.join(manifest).is_file() {
            roots.push(path);
        }
    }
    match roots.len() {
        0 => Ok(None),
        1 => Ok(roots.pop()),
        _ => {
            Err("conversation adapter package artifact contains multiple package roots".to_string())
        }
    }
}

fn incoming_version_dir(version_dir: &Path) -> PathBuf {
    let parent = version_dir.parent().unwrap_or_else(|| Path::new("."));
    parent.join(format!(".plugin-incoming-{}", short_nonce()))
}

fn immutable_version_error(spec: &ConversationAdapterPackageInstallSpec) -> AppError {
    AppError::Conflict(format!(
        "conversation adapter package version is immutable: {}@{}",
        spec.package_id(),
        spec.version
    ))
}

fn short_nonce() -> String {
    Uuid::new_v4().to_string()[..16].to_string()
}

pub fn parse_github_install_source(
    source: &crate::backend::infrastructure::conversations::ConversationAdapterPackageInstallSource,
) -> AppResult<GitHubInstallLocation> {
    if source.kind != ConversationAdapterPackageInstallSourceKind::Github {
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
    let path = trimmed.strip_prefix("https://github.com/").ok_or_else(|| {
        AppError::Validation(
            "conversation adapter package source only supports https://github.com URLs".to_string(),
        )
    })?;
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

    Ok(GitHubInstallLocation {
        repo_url: format!("https://github.com/{owner}/{repo}.git"),
        branch,
        path: source_path,
    })
}

async fn clone_github_catalog_source(
    location: &GitHubInstallLocation,
    target: &Path,
) -> AppResult<()> {
    if target.exists() {
        return Err(AppError::Conflict(format!(
            "conversation adapter package staging path already exists: {}",
            target.display()
        )));
    }
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|error| AppError::Storage(error.to_string()))?;
    }

    let mut command_args = vec!["clone".to_string(), "--depth".to_string(), "1".to_string()];
    if let Some(branch) = &location.branch {
        command_args.extend(["--branch".to_string(), branch.clone()]);
    }
    command_args.extend([
        location.repo_url.clone(),
        target.to_string_lossy().to_string(),
    ]);
    let spec = crate::backend::infrastructure::host_process::HostCommandSpec {
        program: PathBuf::from("git"),
        args: command_args,
        env: Vec::new(),
        working_dir: None,
        stdin: crate::backend::infrastructure::host_process::HostInput::Null,
        timeout: Duration::from_secs(120),
        stdout_limit: 1024 * 1024,
        stderr_limit: 256 * 1024,
    };
    let output = crate::backend::infrastructure::host_process::run_host_command_async(spec, None)
        .await
        .map_err(|error| AppError::Process(format!("failed to run git clone: {error:?}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(AppError::External(format!("git clone failed: {stderr}")));
    }
    Ok(())
}
