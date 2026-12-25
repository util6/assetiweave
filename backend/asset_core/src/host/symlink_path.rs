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

fn strip_angle_brackets(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.starts_with('<') && trimmed.ends_with('>') && trimmed.len() >= 2 {
        trimmed[1..trimmed.len() - 1].trim()
    } else {
        trimmed
    }
}

fn is_windows_drive_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
}

fn is_explicitly_anchored_or_absolute(path: &str) -> bool {
    path.starts_with('/')
        || path.starts_with('\\')
        || path.starts_with('~')
        || path.starts_with('@')
        || path.starts_with('%')
        || is_windows_drive_path(path)
}

fn try_normalize_via_host_resolver(raw: &str) -> Option<PathBuf> {
    if !is_explicitly_anchored_or_absolute(raw) {
        return None;
    }
    // Preserve UNC paths verbatim so Unix HostPathResolver never treats them as workspace-relative.
    if raw.starts_with(r"\\") || raw.starts_with("//") {
        return Some(PathBuf::from(raw));
    }
    if let Ok(resolver) = HostPathResolver::current() {
        if let Ok(stored) = resolver.normalize_input(raw) {
            if let Ok(resolved) = resolver.resolve(&stored) {
                return Some(resolved.into_path_buf());
            }
        }
    }
    if raw.starts_with('~') || raw.starts_with('@') {
        return None;
    }
    Some(PathBuf::from(raw))
}

fn strip_windows_verbatim_prefix(raw: &str) -> String {
    if let Some(unc_rest) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc_rest}")
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        raw.to_string()
    }
}

fn canonicalize_key_input(raw: &str) -> String {
    let unwrapped = strip_angle_brackets(raw);
    let stripped = strip_windows_verbatim_prefix(unwrapped);
    if is_explicitly_anchored_or_absolute(&stripped) {
        if let Some(expanded) = try_normalize_via_host_resolver(&stripped) {
            let expanded_str = expanded.to_string_lossy();
            let portable = display_path_or_original(&expanded_str);
            return portable;
        }
    }
    stripped
}

/// Normalizes a Skill file or directory path into a stable comparison/remapping key.
///
/// Strips whitespace and `<...>` wrappers, resolves anchored home/config prefixes when they
/// belong to this machine, unifies path separators to `/`, drops trailing slashes, collapses
/// repeated `/`, and lowercases ASCII on case-insensitive matching.
pub fn normalize_skill_path_key(raw: &str) -> String {
    let candidate = canonicalize_key_input(raw);
    let unified = candidate.replace('\\', "/");
    let mut parts = Vec::new();
    let has_leading_slash = unified.starts_with('/');
    let has_unc_prefix = unified.starts_with("//");
    for segment in unified.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        parts.push(segment.to_ascii_lowercase());
    }
    let joined = parts.join("/");
    if has_unc_prefix {
        format!("//{joined}")
    } else if has_leading_slash {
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

fn expand_raw_path(raw: &str) -> Option<PathBuf> {
    let unwrapped = strip_angle_brackets(raw);
    let stripped = strip_windows_verbatim_prefix(unwrapped);
    try_normalize_via_host_resolver(&stripped)
}

fn canonicalize_to_portable(path: &Path) -> Option<String> {
    let canonical = std::fs::canonicalize(path).ok()?;
    let raw = canonical.to_string_lossy().to_string();
    Some(normalize_portable_string(&raw))
}

fn normalize_portable_string(raw: &str) -> String {
    let stripped = strip_windows_verbatim_prefix(raw);
    display_path_or_original(&stripped)
}

/// Resolves a Skill path (directory or `SKILL.md` file) by following symlinks when present.
///
/// Missing paths (for example, paths captured on another machine) degrade gracefully with
/// `exists_locally: false` and `canonical_path: None` without returning an error.
/// Non-anchored relative paths never probe the current working directory.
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

    if let Some(expanded) = expand_raw_path(trimmed) {
        if let Some(canonical_path) = canonicalize_to_portable(&expanded) {
            let canonical_key = normalize_skill_path_key(&canonical_path);
            let canonical_dir =
                if normalized_dir_key.is_some() || canonical_key.ends_with("/skill.md") {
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
    }

    ResolvedLocalPath {
        exists_locally: false,
        canonical_path: None,
        canonical_dir: None,
        normalized_key,
        normalized_dir_key,
    }
}

/// Canonicalizes a raw local Skill path string into the single remapping lookup key
/// shared by `skills` writes/deletes and `conversations` attribution/aggregation.
pub fn normalize_remapping_key(raw_path: &str) -> String {
    let path_info = resolve_real_path_lossy(raw_path);
    if path_info.normalized_key.is_empty() {
        raw_path.trim().to_ascii_lowercase()
    } else {
        path_info.normalized_key
    }
}

#[cfg(test)]
#[path = "symlink_path_tests.rs"]
mod tests;
