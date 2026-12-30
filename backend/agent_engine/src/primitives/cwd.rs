//! Workspace path normalization shared by every provider adapter.

use std::path::{Path, PathBuf};

use agent_contracts::ProviderError;

/// Canonicalizes a workspace directory before it is handed to a provider runtime.
///
/// Providers compare paths byte-for-byte, so a symlinked workspace (`/tmp` on macOS,
/// linked project folders) must always be resolved to its real path. The caller-supplied
/// relative paths, missing directories, and non-directories are rejected as validation errors.
pub fn canonicalize_workspace(raw: impl AsRef<Path>) -> Result<PathBuf, ProviderError> {
    let raw = raw.as_ref();
    if raw.as_os_str().is_empty() {
        return Err(ProviderError::Validation {
            message: "workspace path must not be empty".to_string(),
        });
    }
    if !raw.is_absolute() {
        return Err(ProviderError::Validation {
            message: format!("workspace path must be absolute: {}", raw.display()),
        });
    }
    let canonical = std::fs::canonicalize(raw).map_err(|error| ProviderError::Validation {
        message: format!(
            "workspace path cannot be resolved ({}): {error}",
            raw.display()
        ),
    })?;
    if !canonical.is_dir() {
        return Err(ProviderError::Validation {
            message: format!("workspace path is not a directory: {}", raw.display()),
        });
    }
    Ok(canonical)
}

/// Returns the canonical workspace as a UTF-8 string, rejecting non-UTF-8 paths.
pub fn canonicalize_workspace_str(raw: impl AsRef<Path>) -> Result<String, ProviderError> {
    let canonical = canonicalize_workspace(raw)?;
    canonical
        .to_str()
        .map(str::to_owned)
        .ok_or_else(|| ProviderError::Validation {
            message: format!("workspace path is not valid UTF-8: {}", canonical.display()),
        })
}

#[cfg(test)]
#[path = "cwd_tests.rs"]
mod tests;
