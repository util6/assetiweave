//! 平台原生交互与文件管理器适配模块
//!
//! 提供在操作系统文件管理器（Finder / Explorer / xdg-open）中定位与打开指定路径的能力。

use crate::backend::application::{AppError, AppResult};
use crate::backend::infrastructure::path_utils::{configure_background_process, expand_path};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::Command,
};

/// 文件管理器命令行调用指令
struct FileManagerInvocation {
    /// 执行程序名称（如 `open`, `explorer`, `xdg-open`）
    program: &'static str,
    /// 命令行参数列表
    args: Vec<OsString>,
}

/// 支持的操作系统文件管理器平台类型
#[derive(Clone, Copy)]
#[allow(dead_code)]
enum FileManagerPlatform {
    Macos,
    Windows,
    Linux,
}

/// 在操作系统的文件管理器中打开或定位指定的路径
///
/// # 参数
/// * `path` - 目标文件或目录的绝对路径或含 `~` 缩写的路径字符串
pub(crate) fn reveal_path(path: String) -> AppResult<()> {
    let path = resolve_reveal_path(&path)?;

    #[cfg(target_os = "macos")]
    {
        let invocation =
            build_file_manager_invocation(&path, path.is_dir(), FileManagerPlatform::Macos);
        return command_status(&invocation);
    }

    #[cfg(target_os = "windows")]
    {
        let invocation =
            build_file_manager_invocation(&path, path.is_dir(), FileManagerPlatform::Windows);
        return command_status(&invocation);
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let invocation =
            build_file_manager_invocation(&path, path.is_dir(), FileManagerPlatform::Linux);
        return command_status(&invocation);
    }

    #[allow(unreachable_code)]
    Err(AppError::External("unsupported platform".to_string()))
}

/// 解析路径并校验其是否存在
fn resolve_reveal_path(path: &str) -> AppResult<PathBuf> {
    let path = expand_path(path)?;
    if !path.exists() {
        return Err(AppError::NotFound(format!(
            "path does not exist: {}",
            path.display()
        )));
    }
    Ok(path)
}

/// 根据目标路径类型与操作系统构建对应的文件管理器命令参数
fn build_file_manager_invocation(
    path: &Path,
    is_dir: bool,
    platform: FileManagerPlatform,
) -> FileManagerInvocation {
    match platform {
        FileManagerPlatform::Macos => FileManagerInvocation {
            program: "open",
            args: vec![OsString::from("-R"), path.as_os_str().to_os_string()],
        },
        FileManagerPlatform::Windows if is_dir => FileManagerInvocation {
            program: "explorer",
            args: vec![path.as_os_str().to_os_string()],
        },
        FileManagerPlatform::Windows => FileManagerInvocation {
            program: "explorer",
            args: vec![OsString::from(format!(
                "/select,{}",
                path.to_string_lossy()
            ))],
        },
        FileManagerPlatform::Linux if is_dir => FileManagerInvocation {
            program: "xdg-open",
            args: vec![path.as_os_str().to_os_string()],
        },
        FileManagerPlatform::Linux => FileManagerInvocation {
            program: "xdg-open",
            args: vec![path
                .parent()
                .unwrap_or(Path::new("."))
                .as_os_str()
                .to_os_string()],
        },
    }
}

/// 执行文件管理器命令并检查返回状态
// Explicit host/env/process entrypoint boundary (ADR-0029 T05).
#[allow(clippy::disallowed_methods)]
fn command_status(invocation: &FileManagerInvocation) -> AppResult<()> {
    let mut command = Command::new(invocation.program);
    command.args(&invocation.args);
    configure_background_process(&mut command);
    let status = command.status()?;
    if status.success() {
        Ok(())
    } else {
        Err(AppError::Process(format!(
            "file manager command failed: {status}"
        )))
    }
}

#[cfg(test)]
#[path = "platform_tests.rs"]
mod tests;
