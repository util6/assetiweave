//! Host-level symlink dereferencing and portable path key normalization (#534 / #537).

use crate::host::host_paths::HostPathResolver;
use crate::host::path_utils::display_path_or_original;
use std::path::{Path, PathBuf};

/// Lossy resolution result for a possibly cross-machine local Skill path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedLocalPath {
    /// Whether the path currently exists on this machine's filesystem.
    pub exists_locally: bool,
    /// Canonical real path after following single- or multi-layer symlinks,
    /// formatted as a portable normalized path string when present.
    pub canonical_path: Option<String>,
    /// Canonicalized directory path if `raw_path` points at a `SKILL.md` file.
    pub canonical_dir: Option<String>,
    /// Case-folded, slash-normalized key for cross-platform comparisons and remapping.
    pub normalized_key: String,
    /// Directory key derived when `normalized_key` ends with `/skill.md`.
    pub normalized_dir_key: Option<String>,
}

/// Normalizes a Skill file or directory path into a stable comparison/remapping key.
///
/// Strips whitespace and `<...>` wrappers, unifies path separators to `/`, drops trailing
/// slashes, collapses repeated `/`, and lowercases ASCII on case-insensitive matching.
pub fn normalize_skill_path_key(raw: &str) -> String {
    let trimmed = raw.trim();
    let unwrapped = if trimmed.starts_with('<') && trimmed.ends_with('>') && trimmed.len() >= 2 {
        trimmed[1..trimmed.len() - 1].trim()
    } else {
        trimmed
    };
    let unified = unwrapped.replace('\\', "/");
    let mut parts = Vec::new();
    let has_leading_slash = unified.starts_with('/');
    for segment in unified.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        parts.push(segment.to_ascii_lowercase());
    }
    let joined = parts.join("/");
    if has_leading_slash {
        format!("/{joined}")
    } else {
        joined
    }
}

/// Returns the parent directory key when `normalized_key` points to a `skill.md` entry file.
pub fn skill_dir_key_from_path_key(normalized_key: &str) -> Option<String> {
    let trimmed = normalized_key.strip_suffix("/skill.md")?;
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Normalizes SSH (`git@host:org/repo.git`) and HTTPS (`https://host/org/repo.git`) remotes
/// into a canonical lowercase `host/org/repo` key.
pub fn normalize_git_remote_key(url: &str) -> String {
    let trimmed = url.trim().trim_end_matches('/');
    let trimmed = trimmed.strip_suffix(".git").unwrap_or(trimmed);
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .or_else(|| trimmed.strip_prefix("ssh://"))
        .or_else(|| trimmed.strip_prefix("git://"))
        .unwrap_or(trimmed);
    let normalized = if let Some(rest) = without_scheme.strip_prefix("git@") {
        rest.replacen(':', "/", 1)
    } else {
        // Strip optional `user@` prefix from ssh:// URLs.
        match without_scheme.split_once('@') {
            Some((user, rest)) if !user.contains('/') => rest.to_string(),
            _ => without_scheme.to_string(),
        }
    };
    normalized
        .trim_end_matches('/')
        .replace('\\', "/")
        .to_ascii_lowercase()
}

fn expand_raw_path(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    let unwrapped = if trimmed.starts_with('<') && trimmed.ends_with('>') && trimmed.len() >= 2 {
        trimmed[1..trimmed.len() - 1].trim()
    } else {
        trimmed
    };
    if let Ok(resolver) = HostPathResolver::current() {
        if let Ok(stored) = resolver.normalize_input(unwrapped) {
            if let Ok(resolved) = resolver.resolve(&stored) {
                return resolved.into_path_buf();
            }
        }
    }
    PathBuf::from(unwrapped)
}

fn canonicalize_to_portable(path: &Path) -> Option<String> {
    let canonical = std::fs::canonicalize(path).ok()?;
    let raw = canonical.to_string_lossy().to_string();
    Some(normalize_portable_string(&raw))
}

fn normalize_portable_string(raw: &str) -> String {
    // On Windows canonicalize may emit `\\?\C:\...`; strip the verbatim prefix for comparisons.
    let stripped = raw.strip_prefix(r"\\?\").unwrap_or(raw);
    display_path_or_original(stripped)
}

/// Resolves a Skill path (directory or `SKILL.md` file) by following symlinks when present.
///
/// Missing paths (for example, paths captured on another machine) degrade gracefully with
/// `exists_locally: false` and `canonical_path: None` without returning an error.
pub fn resolve_real_path_lossy(raw_path: &str) -> ResolvedLocalPath {
    let normalized_key = normalize_skill_path_key(raw_path);
    let normalized_dir_key = skill_dir_key_from_path_key(&normalized_key);
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return ResolvedLocalPath {
            exists_locally: false,
            canonical_path: None,
            canonical_dir: None,
            normalized_key,
            normalized_dir_key,
        };
    }

    let expanded = expand_raw_path(trimmed);
    if let Some(canonical_path) = canonicalize_to_portable(&expanded) {
        let canonical_key = normalize_skill_path_key(&canonical_path);
        let canonical_dir = if normalized_dir_key.is_some() || canonical_key.ends_with("/skill.md")
        {
            expanded.parent().and_then(canonicalize_to_portable)
        } else {
            Some(canonical_path.clone())
        };
        return ResolvedLocalPath {
            exists_locally: true,
            canonical_path: Some(canonical_path),
            canonical_dir,
            normalized_key,
            normalized_dir_key,
        };
    }

    ResolvedLocalPath {
        exists_locally: false,
        canonical_path: None,
        canonical_dir: None,
        normalized_key,
        normalized_dir_key,
    }
}

#[cfg(test)]
#[path = "symlink_path_tests.rs"]
mod tests;
