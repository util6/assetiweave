//! CLI 工具包集成、原子二进制同步与 PATH 管理模块（ADR-0032）。
//!
//! 负责检查桌面应用随包附带的 `aiwc(.exe)` 状态、以文件锁与 SHA256 比对
//! 将真实可执行文件原子同步至用户固定目录，并维护跨平台用户 PATH 与托管元数据。

#[cfg(not(windows))]
mod unix;
#[cfg(not(windows))]
use unix as platform;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as platform;

use asset_core::contracts::{
    cli_install_meta_path, parse_cli_install_metadata, serialize_cli_install_metadata, AppError,
    AppResult, CliInstallMetadata, CliManagedBy, CLI_INSTALL_META_SCHEMA_VERSION,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};
use tempfile::NamedTempFile;

/// 附带 CLI 工具在资源目录下的相对路径
const TOOL_DIR: &str = "bundled-cli/cli";
/// CLI 主程序名称（保留 `CLI_ALIAS` 常量供 `scripts/release-audit.js` 校验）
const CLI_ALIAS: &str = "aiwc";
/// Unix 兼容软链接旧入口名
#[cfg_attr(windows, allow(dead_code))]
const LEGACY_CLI_NAME: &str = "assetiweave-cli";
/// 同目录跨进程安装锁文件名
const INSTALL_LOCK_FILE: &str = ".aiwc-install.lock";

/// CLI 工具在系统中的状态快照
#[derive(Debug, Clone, Serialize)]
pub(crate) struct CliToolsStatus {
    /// 应用内部是否打包包含了 `aiwc(.exe)` 可执行文件
    pub(crate) bundled: bool,
    /// 用户目录下是否已安装可执行的 `aiwc(.exe)`
    pub(crate) installed: bool,
    /// 真实 Shell/系统 PATH 中是否已解析到该安装目录
    pub(crate) path_configured: bool,
    /// 随包附带版本与本地已安装二进制 SHA256 是否不一致
    pub(crate) update_available: bool,
    /// 目标安装目录路径字符串
    pub(crate) install_dir: String,
    /// 应该加入 PATH 的条目路径字符串
    pub(crate) path_entry: String,
    /// 兼容旧前端字段名，现指向真实落盘的 `aiwc(.exe)` 绝对路径
    pub(crate) shim_path: String,
    /// 应用打包自带的 CLI 可执行文件绝对路径（若存在）
    pub(crate) bundled_cli_path: Option<String>,
    /// 兼容旧前端字段（`assetiweave-engine` 已退役，始终为 `None`）
    pub(crate) bundled_engine_path: Option<String>,
    /// 元数据记录的本地已安装版本号
    pub(crate) installed_version: Option<String>,
    /// 当前桌面包内置的 CLI 版本号
    pub(crate) bundled_version: Option<String>,
    /// 若 PATH 优先命中了另一份 `aiwc`，返回被遮蔽的目标路径
    pub(crate) shadowed_by: Option<String>,
    /// 托管来源（`desktop` | `standalone`）
    pub(crate) managed_by: Option<String>,
    /// 描述当前状态的可读提示信息
    pub(crate) message: String,
}

/// 桌面启动时自动同步 CLI 的结果摘要
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SyncStartupOutcome {
    pub(crate) bundled_found: bool,
    pub(crate) binary_updated: bool,
    pub(crate) path_configured_now: bool,
    pub(crate) install_path: Option<String>,
}

/// 查询当前 CLI 工具在本地系统中的安装、版本与 PATH 状态
pub(crate) fn status(app: &AppHandle) -> AppResult<CliToolsStatus> {
    let resource_dir = resolve_resource_dir(app)?;
    let install_dir = platform::install_dir()?;
    let home_dir = asset_core::host::app_home_dir().ok();
    let shell = platform::read_shell_path();
    Ok(build_status_at(
        &resource_dir,
        &install_dir,
        home_dir.as_deref(),
        &shell,
    ))
}

/// 手动安装/修复：强制原子同步二进制、写托管元数据并强制写入用户 PATH
pub(crate) fn install(app: &AppHandle) -> AppResult<CliToolsStatus> {
    let resource_dir = resolve_resource_dir(app)?;
    let install_dir = platform::install_dir()?;
    let home_dir = asset_core::host::app_home_dir().ok();
    let shell = platform::read_shell_path();
    let bundled_cli = bundled_cli_path(&resource_dir);
    if !platform::is_executable(&bundled_cli) {
        return Err(AppError::External(format!(
            "bundled aiwc binary is missing from {}",
            bundled_cli.display()
        )));
    }

    let (target_path, sha256, _updated) = install_binary_atomic(&bundled_cli, &install_dir)?;
    platform::add_to_path(&install_dir, &shell)
        .map_err(|error| AppError::external(format!("configure user PATH: {error}")))?;

    if let Some(home) = home_dir.as_deref() {
        let meta = build_desktop_metadata(&target_path, sha256, true);
        write_metadata_atomic(home, &meta)?;
    }

    let refreshed_shell = platform::read_shell_path();
    let mut next = build_status_at(
        &resource_dir,
        &install_dir,
        home_dir.as_deref(),
        &refreshed_shell,
    );
    next.message = format!("aiwc installed in {}", install_dir.display());
    Ok(next)
}

/// 桌面启动后台自动绑定/升级同步。
pub(crate) fn sync_on_startup(app: &AppHandle) -> AppResult<SyncStartupOutcome> {
    let resource_dir = resolve_resource_dir(app)?;
    let install_dir = platform::install_dir()?;
    let home_dir = asset_core::host::app_home_dir().ok();
    let shell = platform::read_shell_path();
    sync_on_startup_at(
        &resource_dir,
        &install_dir,
        home_dir.as_deref(),
        &shell,
        platform::add_to_path,
    )
}

fn sync_on_startup_at<F>(
    resource_dir: &Path,
    install_dir: &Path,
    home_dir: Option<&Path>,
    shell: &platform::ShellPath,
    add_to_path: F,
) -> AppResult<SyncStartupOutcome>
where
    F: FnOnce(&Path, &platform::ShellPath) -> io::Result<()>,
{
    let bundled_cli = bundled_cli_path(resource_dir);
    if !platform::is_executable(&bundled_cli) {
        return Ok(SyncStartupOutcome {
            bundled_found: false,
            binary_updated: false,
            path_configured_now: false,
            install_path: None,
        });
    }

    let (target_path, sha256, binary_updated) = install_binary_atomic(&bundled_cli, install_dir)?;
    let existing_meta = home_dir.and_then(read_metadata);
    let already_auto_configured = existing_meta
        .as_ref()
        .is_some_and(|meta| meta.path_auto_configured_once);

    let mut path_configured_now = false;
    if !already_auto_configured && !shell.contains_dir(install_dir) {
        add_to_path(install_dir, shell)
            .map_err(|error| AppError::external(format!("configure user PATH: {error}")))?;
        path_configured_now = true;
    }

    let should_write_meta = binary_updated
        || !already_auto_configured
        || existing_meta.as_ref().is_none_or(|meta| {
            meta.managed_by != CliManagedBy::Desktop
                || meta.installed_sha256 != sha256
                || meta.installed_version != env!("CARGO_PKG_VERSION")
        });

    if should_write_meta {
        if let Some(home) = home_dir {
            let meta = build_desktop_metadata(&target_path, sha256, true);
            write_metadata_atomic(home, &meta)?;
        }
    }

    Ok(SyncStartupOutcome {
        bundled_found: true,
        binary_updated,
        path_configured_now,
        install_path: Some(target_path.to_string_lossy().to_string()),
    })
}

fn build_status_at(
    resource_dir: &Path,
    install_dir: &Path,
    home_dir: Option<&Path>,
    shell: &platform::ShellPath,
) -> CliToolsStatus {
    let bundled_cli = bundled_cli_path(resource_dir);
    let target = install_dir.join(executable_name(CLI_ALIAS));
    let bundled = platform::is_executable(&bundled_cli);
    let installed = platform::is_executable(&target);
    let update_available = match (bundled, installed) {
        (true, true) => sha256_file(&bundled_cli).ok() != sha256_file(&target).ok(),
        _ => false,
    };

    let (path_configured, shadowed_by) = match shell.first_cli() {
        Some(found) if platform::same_path(&found, &target) => (true, None),
        Some(other) => (false, Some(other.to_string_lossy().to_string())),
        None => (installed && shell.contains_dir(install_dir), None),
    };

    let metadata = home_dir.and_then(read_metadata);
    let installed_version = metadata.as_ref().map(|meta| meta.installed_version.clone());
    let managed_by = metadata
        .as_ref()
        .map(|meta| meta.managed_by.as_str().to_string());
    let bundled_version = bundled.then(|| env!("CARGO_PKG_VERSION").to_string());

    let message = match (
        bundled,
        installed,
        update_available,
        shadowed_by.as_deref(),
        path_configured,
    ) {
        (false, _, _, _, _) => {
            "Bundled aiwc binary is not available in this app build.".to_string()
        }
        (true, false, _, _, _) => "aiwc is bundled with the app but not yet installed.".to_string(),
        (true, true, _, Some(other), _) => format!(
            "Another aiwc at {other} takes precedence over {}.",
            target.display()
        ),
        (true, true, true, None, _) => {
            "A newer or matching bundled aiwc version is ready to sync.".to_string()
        }
        (true, true, false, None, false) => {
            "aiwc is installed; restart your terminal or repair PATH to use it.".to_string()
        }
        (true, true, false, None, true) => "aiwc is installed and reachable from PATH.".to_string(),
    };

    CliToolsStatus {
        bundled,
        installed,
        path_configured,
        update_available,
        install_dir: install_dir.to_string_lossy().to_string(),
        path_entry: install_dir.to_string_lossy().to_string(),
        shim_path: target.to_string_lossy().to_string(),
        bundled_cli_path: bundled.then(|| bundled_cli.to_string_lossy().to_string()),
        bundled_engine_path: None,
        installed_version,
        bundled_version,
        shadowed_by,
        managed_by,
        message,
    }
}

pub(super) fn install_binary_atomic(
    source: &Path,
    install_dir: &Path,
) -> AppResult<(PathBuf, String, bool)> {
    fs::create_dir_all(install_dir).map_err(|error| {
        AppError::external(format!(
            "create CLI install directory {}: {error}",
            install_dir.display()
        ))
    })?;

    let lock_path = install_dir.join(INSTALL_LOCK_FILE);
    let lock_file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .map_err(|error| {
            AppError::external(format!(
                "open install lock {}: {error}",
                lock_path.display()
            ))
        })?;
    lock_file.lock().map_err(|error| {
        AppError::external(format!(
            "lock install file {}: {error}",
            lock_path.display()
        ))
    })?;

    let source_sha = sha256_file(source).map_err(|error| {
        AppError::external(format!("hash bundled aiwc {}: {error}", source.display()))
    })?;
    let target = install_dir.join(executable_name(CLI_ALIAS));

    if target.is_file() && sha256_file(&target).ok().as_deref() == Some(source_sha.as_str()) {
        platform::post_install_housekeeping(&target)
            .map_err(|error| AppError::external(format!("finalize aiwc install: {error}")))?;
        return Ok((target, source_sha, false));
    }

    let mut temp = NamedTempFile::new_in(install_dir).map_err(|error| {
        AppError::external(format!(
            "create temp aiwc in {}: {error}",
            install_dir.display()
        ))
    })?;
    {
        let mut reader = File::open(source).map_err(|error| {
            AppError::external(format!("open bundled aiwc {}: {error}", source.display()))
        })?;
        io::copy(&mut reader, temp.as_file_mut()).map_err(|error| {
            AppError::external(format!("copy bundled aiwc to temp file: {error}"))
        })?;
        temp.as_file()
            .sync_all()
            .map_err(|error| AppError::external(format!("sync temp aiwc file: {error}")))?;
    }

    platform::replace_executable(temp, &target).map_err(|error| {
        AppError::external(format!("replace aiwc {}: {error}", target.display()))
    })?;
    platform::post_install_housekeeping(&target)
        .map_err(|error| AppError::external(format!("finalize aiwc install: {error}")))?;
    Ok((target, source_sha, true))
}

fn read_metadata(home_dir: &Path) -> Option<CliInstallMetadata> {
    let path = cli_install_meta_path(home_dir);
    let raw = fs::read_to_string(path).ok()?;
    parse_cli_install_metadata(&raw).ok()
}

fn write_metadata_atomic(home_dir: &Path, meta: &CliInstallMetadata) -> AppResult<()> {
    fs::create_dir_all(home_dir).map_err(|error| {
        AppError::external(format!("create app home {}: {error}", home_dir.display()))
    })?;
    let serialized = serialize_cli_install_metadata(meta)
        .map_err(|error| AppError::external(format!("serialize cli install metadata: {error}")))?;
    let mut temp = NamedTempFile::new_in(home_dir)
        .map_err(|error| AppError::external(format!("create temp metadata file: {error}")))?;
    temp.write_all(serialized.as_bytes())
        .and_then(|()| temp.as_file().sync_all())
        .map_err(|error| AppError::external(format!("write temp metadata file: {error}")))?;
    let meta_path = cli_install_meta_path(home_dir);
    temp.persist(&meta_path).map_err(|error| {
        AppError::external(format!("persist metadata {}: {error}", meta_path.display()))
    })?;
    Ok(())
}

fn build_desktop_metadata(
    target_path: &Path,
    installed_sha256: String,
    path_auto_configured_once: bool,
) -> CliInstallMetadata {
    CliInstallMetadata {
        schema_version: CLI_INSTALL_META_SCHEMA_VERSION,
        managed_by: CliManagedBy::Desktop,
        installed_version: env!("CARGO_PKG_VERSION").to_string(),
        installed_sha256,
        install_path: target_path.to_string_lossy().to_string(),
        desktop_app_path: std::env::current_exe()
            .ok()
            .map(|path| path.to_string_lossy().to_string()),
        path_auto_configured_once,
        updated_at: chrono::Utc::now().to_rfc3339(),
    }
}

fn resolve_resource_dir(app: &AppHandle) -> AppResult<PathBuf> {
    app.path()
        .resource_dir()
        .map_err(|error| AppError::external(format!("resolve app resource directory: {error}")))
}

fn bundled_cli_path(resource_dir: &Path) -> PathBuf {
    resource_dir.join(TOOL_DIR).join(executable_name(CLI_ALIAS))
}

fn executable_name(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

fn sha256_file(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

#[cfg(test)]
#[path = "cli_tools_tests.rs"]
mod tests;
