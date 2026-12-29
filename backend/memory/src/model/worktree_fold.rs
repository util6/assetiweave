//! Deterministic Git worktree path folding back to the owning main repository.
//!
//! Never guesses across ambiguous repositories and never mutates legacy `.state/projects/*.json`.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use super::slug::project_path_to_slug;

fn strip_windows_verbatim_prefix(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.starts_with("//?/unc/") {
        format!("//{}", &raw[8..])
    } else if lower.starts_with("//?/") {
        raw[4..].to_string()
    } else {
        raw.to_string()
    }
}

fn normalize_slashes_trimmed(path: &str) -> String {
    let replaced = path.trim().replace('\\', "/");
    let normalized = strip_windows_verbatim_prefix(&replaced);
    let trimmed = normalized.trim_end_matches('/');
    if trimmed.is_empty() && !normalized.is_empty() {
        "/".to_string()
    } else {
        trimmed.to_string()
    }
}

fn normalize_for_storage_lossy(path: &str) -> String {
    let trimmed = normalize_slashes_trimmed(path);
    if trimmed.is_empty() {
        return String::new();
    }
    asset_core::host::path_utils::normalize_path_for_storage(&trimmed)
        .map(|s| normalize_slashes_trimmed(&s))
        .unwrap_or(trimmed)
}

fn expand_path_lossy(path: &str) -> PathBuf {
    asset_core::host::path_utils::expand_path(path).unwrap_or_else(|_| PathBuf::from(path))
}

fn path_basename_lower(path: &str) -> Option<String> {
    let clean = normalize_slashes_trimmed(path);
    let name = clean.rsplit('/').next()?.trim();
    (!name.is_empty() && name != "~").then(|| name.to_ascii_lowercase())
}

/// Returns true if `raw_path` matches a known Git worktree directory layout.
pub fn is_worktree_like_path(raw_path: &str) -> bool {
    let lower = normalize_slashes_trimmed(raw_path).to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    if lower.contains("/.t3/worktrees/")
        || lower.contains("/.codex/worktrees/")
        || lower.contains("/.claude/worktrees/")
        || lower.contains("/.worktrees/")
    {
        return true;
    }
    lower
        .split('/')
        .any(|segment| segment.len() > "-worktrees".len() && segment.ends_with("-worktrees"))
}

/// Pre-deduped, memoized worktree path folder for batch session scans.
#[derive(Debug, Default)]
pub struct WorktreeFolder {
    known_non_worktree: Vec<String>,
    cache: HashMap<String, String>,
}

impl WorktreeFolder {
    pub fn new(known_project_paths: &[String]) -> Self {
        Self {
            known_non_worktree: dedupe_known_non_worktree_paths(known_project_paths),
            cache: HashMap::new(),
        }
    }

    pub fn resolve(&mut self, raw_path: &str) -> String {
        let original = normalize_for_storage_lossy(raw_path);
        if original.is_empty() {
            return String::new();
        }
        if let Some(cached) = self.cache.get(&original) {
            return cached.clone();
        }
        let resolved =
            resolve_canonical_project_path_with_deduped(&original, &self.known_non_worktree);
        self.cache.insert(original, resolved.clone());
        resolved
    }
}

fn resolve_canonical_project_path_with_deduped(
    original: &str,
    known_non_worktree: &[String],
) -> String {
    let expanded = expand_path_lossy(original);
    if let Some(main_repo) = resolve_live_git_worktree_root(&expanded) {
        return normalize_for_storage_lossy(&main_repo.to_string_lossy());
    }

    // Only apply deleted-worktree heuristic patterns when the path does not exist on disk.
    if expanded.exists() {
        return original.to_string();
    }

    if let Some(folded) = resolve_deleted_worktree_pattern(original, known_non_worktree) {
        return normalize_for_storage_lossy(&folded);
    }

    original.to_string()
}

/// Fold a live or deleted worktree path back to its owning main repository path when unambiguous.
///
/// Order of resolution:
/// 1. Live directory (or ancestor) containing a `.git` regular file with `gitdir: <main>/.git/worktrees/<wt>`.
/// 2. Deleted directory matching deterministic worktree patterns:
///    - `<parent>/<repo>/.worktrees/<wt>` → `<parent>/<repo>`
///    - `<parent>/<repo>-worktrees/<wt>` → `<parent>/<repo>` (when in `known_project_paths` or present on disk)
///    - `*/.t3/worktrees/<repo_name>/<wt>` → unique non-worktree basename match in `known_project_paths`
///
/// Ambiguous or unrecognized paths are returned normalized without guessing.
pub fn resolve_canonical_project_path(raw_path: &str, known_project_paths: &[String]) -> String {
    let original = normalize_for_storage_lossy(raw_path);
    if original.is_empty() {
        return String::new();
    }
    let known = dedupe_known_non_worktree_paths(known_project_paths);
    resolve_canonical_project_path_with_deduped(&original, &known)
}

/// Fold a worktree path to its canonical project slug.
pub fn resolve_canonical_project_slug(raw_path: &str, known_project_paths: &[String]) -> String {
    let canonical = resolve_canonical_project_path(raw_path, known_project_paths);
    project_path_to_slug(&canonical)
}

fn resolve_live_git_worktree_root(path: &Path) -> Option<PathBuf> {
    let mut current = if path.is_file() {
        path.parent()?.to_path_buf()
    } else if path.is_dir() {
        path.to_path_buf()
    } else {
        return None;
    };

    loop {
        let dot_git = current.join(".git");
        if dot_git.is_dir() {
            // Regular repository root, not a linked worktree.
            return None;
        }
        if dot_git.is_file() {
            return parse_worktree_gitdir_file(&dot_git, &current);
        }
        if !current.pop() {
            return None;
        }
    }
}

fn parse_worktree_gitdir_file(dot_git_file: &Path, worktree_dir: &Path) -> Option<PathBuf> {
    let content = fs::read_to_string(dot_git_file).ok()?;
    let first_line = content.lines().next()?.trim();
    let (key, value) = first_line.split_once(':')?;
    if !key.trim().eq_ignore_ascii_case("gitdir") {
        return None;
    }
    let raw_target = value.trim();
    if raw_target.is_empty() {
        return None;
    }

    let resolved = {
        let candidate = Path::new(raw_target);
        if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            worktree_dir.join(candidate)
        }
    };
    let canonical = fs::canonicalize(&resolved).unwrap_or(resolved);
    extract_main_repo_from_gitdir(&canonical)
}

fn extract_main_repo_from_gitdir(gitdir: &Path) -> Option<PathBuf> {
    let raw = normalize_slashes_trimmed(&gitdir.to_string_lossy());
    let lower = raw.to_ascii_lowercase();
    let marker = "/.git/worktrees/";
    let idx = lower.find(marker)?;
    let main_repo = raw[..idx].trim_end_matches('/');
    if main_repo.is_empty() {
        return None;
    }
    Some(PathBuf::from(main_repo))
}

fn dedupe_known_non_worktree_paths(known_project_paths: &[String]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for raw in known_project_paths {
        let normalized = normalize_for_storage_lossy(raw);
        if normalized.is_empty() || is_worktree_like_path(&normalized) {
            continue;
        }
        let dedupe_key = normalized.to_ascii_lowercase();
        if seen.insert(dedupe_key) {
            out.push(normalized);
        }
    }
    out
}

fn resolve_deleted_worktree_pattern(
    normalized_path: &str,
    known_non_worktree: &[String],
) -> Option<String> {
    let lower = normalized_path.to_ascii_lowercase();

    // Pattern 1: <parent>/<repo>/.worktrees/<wt>[/...]
    if let Some(idx) = lower.find("/.worktrees/") {
        let parent_repo = normalized_path[..idx].trim_end_matches('/');
        if !parent_repo.is_empty() && parent_repo != "~" {
            return Some(parent_repo.to_string());
        }
    }

    // Pattern 2: <parent>/<repo>-worktrees/<wt>[/...]
    let segments: Vec<&str> = normalized_path.split('/').collect();
    for (idx, segment) in segments.iter().enumerate() {
        let seg_lower = segment.to_ascii_lowercase();
        if seg_lower.len() > "-worktrees".len() && seg_lower.ends_with("-worktrees") {
            let repo_name = &segment[..segment.len() - "-worktrees".len()];
            if repo_name.is_empty() || idx + 1 >= segments.len() {
                continue;
            }
            let mut prefix_parts = segments[..idx].to_vec();
            prefix_parts.push(repo_name);
            let candidate = normalize_slashes_trimmed(&prefix_parts.join("/"));
            if candidate.is_empty() || candidate == "~" {
                continue;
            }
            let candidate_lower = candidate.to_ascii_lowercase();
            let known_match = known_non_worktree
                .iter()
                .find(|known| known.to_ascii_lowercase() == candidate_lower)
                .cloned();
            if let Some(matched) = known_match {
                return Some(matched);
            }
            if expand_path_lossy(&candidate).is_dir() {
                return Some(candidate);
            }
            return None;
        }
    }

    // Pattern 3: */.t3/worktrees/<repo_name>/<wt>[/...]
    if let Some(idx) = lower.find("/.t3/worktrees/") {
        let rest = &normalized_path[idx + "/.t3/worktrees/".len()..];
        let mut parts = rest.split('/').filter(|s| !s.is_empty());
        let repo_name = parts.next()?.to_ascii_lowercase();
        let _wt_name = parts.next()?;
        let matches: Vec<&String> = known_non_worktree
            .iter()
            .filter(|candidate| path_basename_lower(candidate).as_deref() == Some(&repo_name))
            .collect();
        if matches.len() == 1 {
            return Some(matches[0].clone());
        }
    }

    // Pattern 4: */.codex/worktrees/<wt_hash>/<repo_name>[/...]
    if let Some(idx) = lower.find("/.codex/worktrees/") {
        let rest = &normalized_path[idx + "/.codex/worktrees/".len()..];
        let mut parts = rest.split('/').filter(|s| !s.is_empty());
        let _wt_hash = parts.next()?;
        let repo_name = parts.next()?.to_ascii_lowercase();
        let matches: Vec<&String> = known_non_worktree
            .iter()
            .filter(|candidate| path_basename_lower(candidate).as_deref() == Some(&repo_name))
            .collect();
        if matches.len() == 1 {
            return Some(matches[0].clone());
        }
    }

    None
}

#[cfg(test)]
#[path = "worktree_fold_tests.rs"]
mod tests;
