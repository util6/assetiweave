//! Skill-domain filesystem path helpers (asset resolution, git metadata, skill roots).

use crate::catalog::{Asset, GitRepositoryInfo, GitSyncStatus};
use asset_core::contracts::{InfraError, InfraResult};
use asset_core::host::path_utils::{
    app_home_dir, configure_background_process, display_path, expand_path, find_git_root,
    normalize_relative_path,
};
use std::path::{Path, PathBuf};
use std::process::Command;

/// 把资产记录的便携存储路径展开为当前主机可访问的真实路径。
///
/// `assets.stored_path` 只保存锚点形式（`~/`、`@config/` 等），任何文件 I/O、
/// 存在性判断或路径相等比较都必须先经过本函数，严禁直接 `Path::new(&asset.stored_path)`。
pub fn resolve_asset_path(asset: &Asset) -> InfraResult<PathBuf> {
    expand_path(&asset.stored_path)
}

pub fn default_skill_backup_root() -> InfraResult<PathBuf> {
    let home = app_home_dir()?;
    Ok(default_skill_backup_root_at(&home))
}

pub fn default_skill_backup_root_at(home: &Path) -> PathBuf {
    home.join("skills")
}

pub fn legacy_skill_backup_root() -> InfraResult<PathBuf> {
    let home = app_home_dir()?;
    Ok(home.join("library").join("skills"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitRepoMetadata {
    pub repo_root: PathBuf,
    pub remote_url: Option<String>,
    pub branch: Option<String>,
    pub commit_sha: Option<String>,
    pub sync_status: GitSyncStatus,
}

pub fn inspect_git_repo_metadata(path: &Path) -> Option<GitRepoMetadata> {
    let repo_root = find_git_root(path)?;
    let remote_url = git_remote_url(&repo_root);
    let branch = git_current_branch(&repo_root);
    let commit_sha = git_output(&repo_root, &["rev-parse", "HEAD"]);
    let sync_status = inspect_git_sync_status(&repo_root);
    Some(GitRepoMetadata {
        repo_root,
        remote_url,
        branch,
        commit_sha,
        sync_status,
    })
}

fn inspect_git_sync_status(root: &Path) -> GitSyncStatus {
    if git_output(root, &["status", "--porcelain"]).is_some() {
        return GitSyncStatus::Dirty;
    }
    if let Some(counts) = git_output(
        root,
        &["rev-list", "--left-right", "--count", "HEAD...@{upstream}"],
    ) {
        let mut parts = counts.split_whitespace();
        let ahead = parts
            .next()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        let behind = parts
            .next()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        return match (ahead, behind) {
            (0, 0) => GitSyncStatus::Clean,
            (a, 0) if a > 0 => GitSyncStatus::Ahead,
            (0, b) if b > 0 => GitSyncStatus::Behind,
            _ => GitSyncStatus::Diverged,
        };
    }
    GitSyncStatus::Clean
}

pub fn git_repository_for_path(path: &Path) -> Option<GitRepositoryInfo> {
    let root = find_git_root(path)?;
    let remote_url = git_remote_url(&root);
    let web_url = remote_url
        .as_deref()
        .and_then(|remote| git_browser_url(remote, &root, path));
    let root_path = camino::Utf8Path::from_path(&root)?.as_str().to_string();
    let display_root_path = display_path(&root_path).unwrap_or_else(|_| root_path.clone());
    Some(GitRepositoryInfo {
        root_path,
        display_root_path,
        remote_url,
        web_url,
    })
}

fn git_remote_url(root: &Path) -> Option<String> {
    git_output(root, &["remote", "get-url", "origin"])
        .or_else(|| {
            let first_remote = git_output(root, &["remote"])?
                .lines()
                .map(str::trim)
                .find(|remote| !remote.is_empty())?
                .to_string();
            git_output(root, &["remote", "get-url", &first_remote])
        })
        .map(|remote| sanitize_git_remote(&remote))
}

pub(crate) fn sanitize_git_remote(remote: &str) -> String {
    let Some(scheme_end) = remote.find("://") else {
        return remote.to_string();
    };
    let authority_start = scheme_end + 3;
    let suffix = &remote[authority_start..];
    let authority_end = suffix.find(['/', '?', '#']).unwrap_or(suffix.len());
    let authority = &suffix[..authority_end];
    let Some(userinfo_end) = authority.rfind('@') else {
        return remote.to_string();
    };

    format!(
        "{}://{}{}",
        &remote[..scheme_end],
        &authority[userinfo_end + 1..],
        &suffix[authority_end..]
    )
}

pub fn git_browser_url(remote: &str, root: &Path, path: &Path) -> Option<String> {
    let repo_base = github_repo_base(remote)?;
    let branch = git_current_branch(root).unwrap_or_else(|| "HEAD".to_string());
    let relative = path.strip_prefix(root).ok()?;
    let relative = normalize_relative_path(relative);
    let branch = encode_url_component(&branch);
    if relative.is_empty() {
        Some(format!("{repo_base}/tree/{branch}"))
    } else {
        Some(format!(
            "{repo_base}/tree/{branch}/{}",
            encode_url_path(&relative)
        ))
    }
}

fn github_repo_base(remote: &str) -> Option<String> {
    let trimmed = remote.trim().trim_end_matches(".git");
    if let Some(path) = trimmed.strip_prefix("git@github.com:") {
        return Some(format!("https://github.com/{path}"));
    }
    if let Some(path) = trimmed.strip_prefix("ssh://git@github.com/") {
        return Some(format!("https://github.com/{path}"));
    }
    trimmed
        .strip_prefix("https://github.com/")
        .map(|path| format!("https://github.com/{path}"))
        .or_else(|| {
            trimmed
                .strip_prefix("http://github.com/")
                .map(|path| format!("https://github.com/{path}"))
        })
}

fn git_current_branch(root: &Path) -> Option<String> {
    git_output(root, &["branch", "--show-current"])
        .or_else(|| {
            git_output(root, &["rev-parse", "--abbrev-ref", "HEAD"])
                .filter(|branch| branch != "HEAD")
        })
        .or_else(|| {
            git_output(
                root,
                &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
            )
            .and_then(|branch| branch.strip_prefix("origin/").map(str::to_string))
        })
}

// Explicit host process boundary: git metadata read for skill scanner (ADR-0029 T05).
#[allow(clippy::disallowed_methods)]
fn git_output(root: &Path, args: &[&str]) -> Option<String> {
    let mut command = Command::new("git");
    command
        .args(args)
        .current_dir(root)
        .env("GIT_OPTIONAL_LOCKS", "0");
    configure_background_process(&mut command);
    let output = command.output().ok()?;
    if !output.status.success() {
        return None;
    }
    let value = String::from_utf8(output.stdout).ok()?.trim().to_string();
    (!value.is_empty()).then_some(value)
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GitPullOutcome {
    pub success: bool,
    pub changed: bool,
    pub message: String,
}

// Explicit host process boundary: git pull for skill scanner sources (ADR-0029 T05).
#[allow(clippy::disallowed_methods)]
pub fn pull_git_repository(root: &Path) -> InfraResult<GitPullOutcome> {
    let resolved_path = match root.to_str() {
        Some(s) if s.starts_with('~') => expand_path(s)?,
        _ => root.to_path_buf(),
    };
    if !resolved_path.exists() {
        return Err(InfraError::NotFound(format!(
            "git repository path does not exist: {}",
            resolved_path.display()
        )));
    }
    let git_root = find_git_root(&resolved_path).unwrap_or(resolved_path);
    let mut command = Command::new("git");
    command
        .args(["pull", "--ff-only"])
        .current_dir(&git_root)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0");
    configure_background_process(&mut command);

    let output = command
        .output()
        .map_err(|e| InfraError::Process(format!("failed to execute git pull: {e}")))?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();

    let success = output.status.success();
    let message = if !stderr.is_empty() && !success {
        stderr
    } else if !stdout.is_empty() {
        stdout
    } else if !stderr.is_empty() {
        stderr
    } else if success {
        "Already up to date".to_string()
    } else {
        "git pull failed with unknown error".to_string()
    };

    let changed =
        success && !message.contains("Already up to date") && !message.contains("已经是最新");

    Ok(GitPullOutcome {
        success,
        changed,
        message,
    })
}

fn encode_url_path(path: &str) -> String {
    path.split('/')
        .map(encode_url_component)
        .collect::<Vec<_>>()
        .join("/")
}

fn encode_url_component(value: &str) -> String {
    let mut encoded = String::new();
    for byte in value.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                encoded.push(*byte as char)
            }
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}

pub fn is_app_library_path(path: &Path) -> bool {
    let filesystem = asset_core::host::host_filesystem::HostFilesystem::current();
    if let Ok(home) = app_home_dir() {
        let skills_root = home.join("skills");
        if filesystem.is_within(path, &skills_root) {
            let system_root = skills_root.join(".system");
            if !filesystem.is_within(path, &system_root) {
                return true;
            }
        }
        let tenants_root = home.join("tenants");
        if let Some(parts) = filesystem.relative_components(path, &tenants_root) {
            if parts.len() >= 2 && parts[1] == "skills" {
                return true;
            }
            if parts.len() >= 3 && parts[1] == "library" && parts[2] == "skills" {
                return true;
            }
        }
    } else if let Some(home) = dirs::home_dir() {
        let skills_root = home.join(".assetiweave").join("skills");
        if filesystem.is_within(path, &skills_root) {
            let system_root = skills_root.join(".system");
            if !filesystem.is_within(path, &system_root) {
                return true;
            }
        }
        let tenants_root = home.join(".assetiweave").join("tenants");
        if let Some(parts) = filesystem.relative_components(path, &tenants_root) {
            if parts.len() >= 2 && parts[1] == "skills" {
                return true;
            }
            if parts.len() >= 3 && parts[1] == "library" && parts[2] == "skills" {
                return true;
            }
        }
    }

    legacy_skill_backup_root()
        .map(|library_root| filesystem.is_within(path, &library_root))
        .unwrap_or(false)
}
