use crate::contracts::InfraError;
use crate::contracts::InfraResult;
use crate::host::host_paths::HostPathResolver;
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
    let path = crate::runtime::config::runtime_config()?.db_path.clone();
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        crate::runtime::config::ensure_test_filesystem_mutation_isolated(
            parent,
            "create_app_db_dir",
        )?;
        fs::create_dir_all(parent)?;
    }
    crate::runtime::storage_migration::migrate_legacy_storage_if_needed(&path)?;
    Ok(path)
}

pub fn ensure_app_library_dirs() -> InfraResult<()> {
    let home = app_home_dir()?;
    ensure_app_library_dirs_at(&home)
}

pub fn ensure_app_library_dirs_at(home: &Path) -> InfraResult<()> {
    crate::runtime::config::ensure_test_filesystem_mutation_isolated(
        home,
        "ensure_app_library_dirs",
    )?;
    fs::create_dir_all(home.join("skills"))?;
    fs::create_dir_all(home.join("library").join("database-backups"))?;
    Ok(())
}

pub fn app_home_dir() -> InfraResult<PathBuf> {
    Ok(crate::runtime::config::runtime_config()?.home_dir.clone())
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
