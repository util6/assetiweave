use crate::backend::domain::{
    AppKind, Asset, ConversationAdapter, ConversationAdapterPackage,
    ConversationAdapterPackageVersion, GitRepositoryInfo, GitSyncStatus,
};
use crate::backend::infrastructure::host_paths::HostPathResolver;
use crate::backend::infrastructure::target_catalog::TargetCatalog;
use crate::backend::infrastructure::{InfraError, InfraResult};
use sha2::{Digest, Sha256};
use std::{fs, path::Path, path::PathBuf, process::Command};
use walkdir::WalkDir;

#[cfg(windows)]
pub fn configure_background_process(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const WINDOWS_CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(WINDOWS_CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
pub fn configure_background_process(_command: &mut Command) {}

pub fn app_db_path() -> InfraResult<PathBuf> {
    let path = crate::backend::infrastructure::runtime::config::runtime_config()?
        .db_path
        .clone();
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)?;
    }
    crate::backend::infrastructure::runtime::storage_migration::migrate_legacy_storage_if_needed(
        &path,
    )?;
    Ok(path)
}

pub fn ensure_app_library_dirs() -> InfraResult<()> {
    let home = app_home_dir()?;
    ensure_app_library_dirs_at(&home)
}

pub fn ensure_app_library_dirs_at(home: &Path) -> InfraResult<()> {
    fs::create_dir_all(home.join("skills"))?;
    fs::create_dir_all(home.join("library").join("database-backups"))?;
    Ok(())
}

pub fn app_home_dir() -> InfraResult<PathBuf> {
    Ok(
        crate::backend::infrastructure::runtime::config::runtime_config()?
            .home_dir
            .clone(),
    )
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

pub fn memory_legacy_archive_root() -> InfraResult<PathBuf> {
    let home = app_home_dir()?;
    Ok(home.join("library").join("memory-legacy"))
}

pub fn default_database_backup_root() -> InfraResult<PathBuf> {
    let home = app_home_dir()?;
    Ok(home.join("library").join("database-backups"))
}

pub fn expand_path(path: &str) -> InfraResult<PathBuf> {
    let resolver = HostPathResolver::current()?;
    let stored = resolver.normalize_input(path)?;
    Ok(resolver.resolve(&stored)?.into_path_buf())
}

pub fn normalize_path_for_storage(path: &str) -> InfraResult<String> {
    let resolver = HostPathResolver::current()?;
    Ok(resolver.normalize_input(path)?.as_str().to_string())
}

/// 把资产记录的便携存储路径展开为当前主机可访问的真实路径。
///
/// `assets.stored_path` 只保存锚点形式（`~/`、`@config/` 等），任何文件 I/O、
/// 存在性判断或路径相等比较都必须先经过本函数，严禁直接 `Path::new(&asset.stored_path)`。
pub fn resolve_asset_path(asset: &Asset) -> InfraResult<PathBuf> {
    expand_path(&asset.stored_path)
}

pub fn normalize_conversation_adapter_paths(adapter: &mut ConversationAdapter) -> InfraResult<()> {
    adapter.manifest_path = adapter
        .manifest_path
        .as_deref()
        .map(normalize_path_for_storage)
        .transpose()?;
    adapter.executable_path = adapter
        .executable_path
        .as_deref()
        .map(normalize_path_for_storage)
        .transpose()?;
    Ok(())
}

pub fn normalize_conversation_adapter_package_paths(
    package: &mut ConversationAdapterPackage,
) -> InfraResult<()> {
    package.install_dir = normalize_path_for_storage(&package.install_dir)?;
    package.manifest_path = normalize_path_for_storage(&package.manifest_path)?;
    package.adapter_manifest_path = normalize_path_for_storage(&package.adapter_manifest_path)?;
    // `source_url` 既可能是本地目录（local_directory / 工作区提升），也可能是 https 或 git 地址。
    // 折叠对 URL 是无操作（不匹配锚点前缀、不含反斜杠），因此统一走归一化。
    package.source_url = package
        .source_url
        .as_deref()
        .map(normalize_path_for_storage)
        .transpose()?;
    Ok(())
}

pub fn normalize_conversation_adapter_version_paths(
    version: &mut ConversationAdapterPackageVersion,
) -> InfraResult<()> {
    version.install_dir = normalize_path_for_storage(&version.install_dir)?;
    Ok(())
}

pub fn normalize_std_path_for_storage(path: &Path) -> InfraResult<String> {
    let path_str = path.to_str().ok_or_else(|| {
        InfraError::Validation(format!(
            "path contains invalid UTF-8 characters and cannot be stored: {path:?}"
        ))
    })?;
    normalize_path_for_storage(path_str)
}

pub fn display_path(path: &str) -> InfraResult<String> {
    let resolver = HostPathResolver::current()?;
    let stored = resolver.normalize_input(path)?;
    Ok(resolver.display(&stored)?.as_str().to_string())
}

pub fn display_path_or_original(path: &str) -> String {
    display_path(path).unwrap_or_else(|_| path.to_string())
}

pub fn find_git_root(path: &Path) -> Option<PathBuf> {
    let mut current = if path.is_dir() {
        path.to_path_buf()
    } else {
        path.parent()?.to_path_buf()
    };

    loop {
        if current.join(".git").exists() {
            return Some(current);
        }
        if !current.pop() {
            return None;
        }
    }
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
    if let Some(counts) = git_output(root, &["rev-list", "--left-right", "--count", "HEAD...@{upstream}"]) {
        let mut parts = counts.split_whitespace();
        let ahead = parts.next().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
        let behind = parts.next().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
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

#[cfg(test)]
#[path = "conversations/path_normalization_tests.rs"]
mod path_normalization_tests;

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

fn sanitize_git_remote(remote: &str) -> String {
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

// Explicit host/env/process boundary (ADR-0029 T05).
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

// Explicit host/env/process boundary (ADR-0029 T05).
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

pub fn detect_target_provider(
    path: &Path,
    catalog: &TargetCatalog,
) -> Option<(String, Option<AppKind>)> {
    let filesystem = crate::backend::infrastructure::host_filesystem::HostFilesystem::current();
    let mut matches = catalog
        .descriptors()
        .iter()
        .flat_map(|descriptor| {
            descriptor.default_targets.iter().filter_map(|target| {
                let target_path = expand_path(&target.path).ok()?;
                filesystem.is_within(path, &target_path).then(|| {
                    (
                        target_path.components().count(),
                        descriptor.id.clone(),
                        descriptor.app_kind_compat,
                    )
                })
            })
        })
        .collect::<Vec<_>>();
    let max_depth = matches.iter().map(|candidate| candidate.0).max()?;
    matches.retain(|candidate| candidate.0 == max_depth);
    let provider_ids = matches
        .iter()
        .map(|candidate| candidate.1.as_str())
        .collect::<std::collections::BTreeSet<_>>();
    if provider_ids.len() > 1 {
        return None;
    }
    matches
        .into_iter()
        .next()
        .map(|(_, provider_id, app_kind)| (provider_id, app_kind))
}

pub fn is_app_library_path(path: &Path) -> bool {
    let filesystem = crate::backend::infrastructure::host_filesystem::HostFilesystem::current();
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

pub fn normalize_relative_path(path: &Path) -> String {
    if let Some(utf8_path) = camino::Utf8Path::from_path(path) {
        return utf8_path
            .components()
            .map(|component| component.as_str())
            .collect::<Vec<_>>()
            .join("/");
    }
    path.display().to_string().replace('\\', "/")
}

pub fn hash_file(path: &Path) -> InfraResult<String> {
    let bytes = fs::read(path)?;
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    Ok(format!("{:x}", hasher.finalize()))
}

pub fn hash_path(path: &Path) -> InfraResult<String> {
    if path.is_dir() {
        hash_dir(path)
    } else {
        hash_file(path)
    }
}

fn hash_dir(path: &Path) -> InfraResult<String> {
    let mut files = Vec::new();
    for entry in WalkDir::new(path).follow_links(false) {
        let entry = entry.map_err(|error| InfraError::External(error.to_string()))?;
        if entry.file_type().is_file() {
            files.push(entry.path().to_path_buf());
        }
    }
    files.sort();

    let mut hasher = Sha256::new();
    for file in files {
        let relative = file
            .strip_prefix(path)
            .map_err(|error| InfraError::External(error.to_string()))?;
        hasher.update(normalize_relative_path(relative).as_bytes());
        hasher.update(b"\0");
        hasher.update(fs::read(file)?);
        hasher.update(b"\0");
    }

    Ok(format!("{:x}", hasher.finalize()))
}

pub fn validate_safe_target_path(path: &str) -> InfraResult<()> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err(InfraError::Validation("path must not be empty".to_string()));
    }
    if trimmed == "/" || trimmed == "\\" || trimmed == "~" || trimmed == "%USERPROFILE%" {
        return Err(InfraError::Validation(format!(
            "path points to root or home directory which is unsafe: {path}"
        )));
    }
    if trimmed.split(['/', '\\']).any(|part| part == "..") {
        return Err(InfraError::Validation(format!(
            "path contains parent directory traversal: {path}"
        )));
    }
    let expanded = expand_path(trimmed)?;
    if expanded.parent().is_none() {
        return Err(InfraError::Validation(format!(
            "path cannot be system root: {path}"
        )));
    }
    if let Ok(home) = dirs::home_dir().ok_or_else(|| InfraError::NotFound("home".to_string())) {
        if expanded == home {
            return Err(InfraError::Validation(format!(
                "path cannot directly be user home directory: {path}"
            )));
        }
    }
    let system_roots = ["/System", "/Windows", "/usr", "/bin", "/sbin", "/etc"];
    for sys in system_roots {
        if expanded.starts_with(sys) {
            return Err(InfraError::Validation(format!(
                "path points to protected system directory: {path}"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "path_utils_tests.rs"]
mod tests;
