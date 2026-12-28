//! Declarative read-only sandbox root resolution, sensitive-path denylist,
//! and generic shell multi-account root discovery (T3 Code, future Orca, etc.).

use crate::adapters::runner::types::ConversationAdapterManifest;
use serde_json::Value as JsonValue;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

/// Sensitive `$HOME`-relative paths that may never be exposed to sandboxed JS plugins.
const SENSITIVE_HOME_RELATIVE_DENYLIST: &[&str] = &[
    ".ssh",
    ".gnupg",
    ".gpg",
    ".aws",
    ".kube",
    ".docker",
    ".config/gh",
    ".npmrc",
    ".netrc",
    "library/keychains",
    "library/cookies",
    "library/mail",
    "library/messages",
];

const SOURCE_CONFIG_PATH_KEYS: &[&str] = &[
    "t3code_home",
    "aionui_home",
    "workbuddy_home",
    "codebuddy_home",
    "codex_home",
    "claude_config_dir",
    "projects_dir",
];

const SOURCE_CONFIG_PATH_ARRAY_KEYS: &[&str] = &["native_roots", "opencode_data_dbs"];

const INSTANCE_HOME_ENV_KEYS: &[&str] = &[
    "CODEX_HOME",
    "CLAUDE_CONFIG_DIR",
    "WORKBUDDY_CONFIG_DIR",
    "CODEBUDDY_CONFIG_DIR",
    "OPENCODE_DATA_DIR",
    "XDG_DATA_HOME",
];

fn normalize_slash_lower(raw: &str) -> String {
    raw.replace('\\', "/").to_ascii_lowercase()
}

/// Validate a manifest-declared `read_roots` entry:
/// must be non-empty, `~/`-rooted (never bare `~`, `/`, relative, or `..`),
/// contain no NUL byte, and not overlap the sensitive-path denylist.
pub fn validate_declared_read_root(raw: &str) -> Result<(), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("entry must not be empty".to_string());
    }
    if trimmed.contains('\0') {
        return Err("entry must not contain NUL byte".to_string());
    }
    if !trimmed.starts_with("~/") && !trimmed.starts_with("~\\") {
        return Err(
            "entry must start with '~/'; bare '~', absolute, and relative paths are forbidden"
                .to_string(),
        );
    }
    let rest = &trimmed[2..];
    if rest.trim_matches(['/', '\\']).is_empty() {
        return Err("entry must point to a subdirectory under '~/'".to_string());
    }
    for component in Path::new(&rest.replace('\\', "/")).components() {
        match component {
            Component::ParentDir => return Err("entry must not contain '..' traversal".to_string()),
            Component::RootDir | Component::Prefix(_) => {
                return Err("entry must stay relative to '~/'".to_string());
            }
            _ => {}
        }
    }
    let normalized_rel = rest
        .replace('\\', "/")
        .trim_matches('/')
        .to_ascii_lowercase();
    for denied in SENSITIVE_HOME_RELATIVE_DENYLIST {
        if normalized_rel == *denied
            || normalized_rel.starts_with(&format!("{denied}/"))
            || denied.starts_with(&format!("{normalized_rel}/"))
        {
            return Err(format!("entry overlaps sensitive path '~/{denied}'"));
        }
    }
    Ok(())
}

/// Check whether an expanded path is safe to expose read-only inside the JS sandbox.
/// Rejects `/`, `$HOME` itself, and any path overlapping the sensitive denylist.
pub fn is_safe_read_root(path: &Path) -> bool {
    if !path.is_absolute() {
        return false;
    }
    if path.parent().is_none() {
        return false;
    }
    let Some(home) = dirs::home_dir() else {
        return true;
    };
    let canonical_home = fs::canonicalize(&home).unwrap_or_else(|_| home.clone());
    if path == home || path == canonical_home {
        return false;
    }
    let rel_opt = path
        .strip_prefix(&canonical_home)
        .ok()
        .or_else(|| path.strip_prefix(&home).ok());
    if let Some(rel) = rel_opt {
        let norm = normalize_slash_lower(&rel.to_string_lossy());
        let trimmed = norm.trim_matches('/');
        if trimmed.is_empty() {
            return false;
        }
        for denied in SENSITIVE_HOME_RELATIVE_DENYLIST {
            if trimmed == *denied || trimmed.starts_with(&format!("{denied}/")) {
                return false;
            }
        }
    }
    true
}

/// Canonicalize an allowed root while tolerating non-existent declared directories
/// (as long as an ancestor exists) so `host.fs.stat` on missing optional paths
/// like `~/.workbuddy-ai` returns `null` instead of triggering a false sandbox warning.
pub fn resolve_root_allow_missing(candidate: &Path) -> Option<PathBuf> {
    if candidate.as_os_str().is_empty() || !candidate.is_absolute() {
        return None;
    }
    if candidate.exists() {
        return fs::canonicalize(candidate).ok();
    }
    let mut missing = Vec::new();
    let mut ancestor = candidate;
    while !ancestor.exists() {
        let name = ancestor.file_name()?;
        if name == ".." {
            return None;
        }
        missing.push(name.to_os_string());
        ancestor = ancestor.parent()?;
    }
    let mut canonical = fs::canonicalize(ancestor).ok()?;
    for part in missing.into_iter().rev() {
        for comp in Path::new(&part).components() {
            if matches!(comp, Component::ParentDir) {
                return None;
            }
        }
        canonical.push(part);
    }
    Some(canonical)
}

fn push_unique_root(out: &mut Vec<PathBuf>, seen: &mut BTreeSet<PathBuf>, path: PathBuf) {
    if seen.insert(path.clone()) {
        out.push(path);
    }
}

fn push_safe_expanded_root(
    out: &mut Vec<PathBuf>,
    seen: &mut BTreeSet<PathBuf>,
    raw: &str,
    file_parent_only: bool,
) {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') || trimmed.contains("://") {
        return;
    }
    let Ok(expanded) = asset_core::host::path_utils::expand_path(trimmed) else {
        return;
    };
    let target = if expanded.is_file() || (file_parent_only && looks_like_db_or_file(&expanded)) {
        expanded.parent().map(Path::to_path_buf).unwrap_or(expanded)
    } else {
        expanded
    };
    if let Some(resolved) = resolve_root_allow_missing(&target) {
        if is_safe_read_root(&resolved) {
            push_unique_root(out, seen, resolved);
        }
    }
}

fn looks_like_db_or_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "db" | "sqlite" | "sqlite3" | "jsonl" | "json" | "zst"
            )
        })
}

fn collect_config_paths(source: &JsonValue, out: &mut Vec<PathBuf>, seen: &mut BTreeSet<PathBuf>) {
    if let Some(location) = source.get("location").and_then(JsonValue::as_str) {
        push_safe_expanded_root(out, seen, location, true);
    }
    let Some(config) = source.get("config").and_then(JsonValue::as_object) else {
        return;
    };
    for key in SOURCE_CONFIG_PATH_KEYS {
        if let Some(raw) = config.get(*key).and_then(JsonValue::as_str) {
            push_safe_expanded_root(out, seen, raw, true);
        }
    }
    for key in SOURCE_CONFIG_PATH_ARRAY_KEYS {
        if let Some(items) = config.get(*key).and_then(JsonValue::as_array) {
            for item in items {
                if let Some(raw) = item.as_str() {
                    push_safe_expanded_root(out, seen, raw, *key == "opencode_data_dbs");
                }
            }
        }
    }
}

/// Inspect `settings.json` inside already-allowed roots for generic shell multi-account
/// `providerInstances` directories (T3 Code, future Orca, etc.).
fn discover_provider_instance_roots(
    base_roots: &[PathBuf],
    out: &mut Vec<PathBuf>,
    seen: &mut BTreeSet<PathBuf>,
) {
    let mut candidate_settings = Vec::new();
    for root in base_roots {
        let direct = root.join("settings.json");
        if direct.is_file() {
            candidate_settings.push(direct);
        }
    }
    for settings_path in candidate_settings {
        let Ok(raw) = fs::read_to_string(&settings_path) else {
            continue;
        };
        let Ok(parsed) = serde_json::from_str::<JsonValue>(&raw) else {
            continue;
        };
        let Some(instances) = parsed
            .get("providerInstances")
            .and_then(JsonValue::as_object)
        else {
            continue;
        };
        for entry in instances.values() {
            if entry.get("enabled").and_then(JsonValue::as_bool) == Some(false) {
                continue;
            }
            if let Some(config) = entry.get("config").and_then(JsonValue::as_object) {
                for key in ["homePath", "shadowHomePath", "configDir"] {
                    if let Some(val) = config.get(key).and_then(JsonValue::as_str) {
                        push_safe_expanded_root(out, seen, val, false);
                    }
                }
            }
            for key in ["homePath", "shadowHomePath"] {
                if let Some(val) = entry.get(key).and_then(JsonValue::as_str) {
                    push_safe_expanded_root(out, seen, val, false);
                }
            }
            let env_lists = [
                entry.get("environment").and_then(JsonValue::as_array),
                entry
                    .get("config")
                    .and_then(|c| c.get("environment"))
                    .and_then(JsonValue::as_array),
            ];
            for env_opt in env_lists.into_iter().flatten() {
                for var in env_opt {
                    let Some(name) = var.get("name").and_then(JsonValue::as_str) else {
                        continue;
                    };
                    if !INSTANCE_HOME_ENV_KEYS
                        .iter()
                        .any(|k| k.eq_ignore_ascii_case(name))
                    {
                        continue;
                    }
                    let Some(value) = var.get("value").and_then(JsonValue::as_str) else {
                        continue;
                    };
                    if name.eq_ignore_ascii_case("OPENCODE_DATA_DIR") {
                        for segment in value.split(',') {
                            push_safe_expanded_root(out, seen, segment, false);
                        }
                    } else {
                        push_safe_expanded_root(out, seen, value, false);
                    }
                }
            }
        }
    }
}

/// Resolve the complete read-only `allowed_roots` list for an embedded-JS driver execution.
pub fn resolve_allowed_read_roots(
    manifest_dir: &Path,
    driver_manifest: Option<&ConversationAdapterManifest>,
    wrapper_manifests: &[(PathBuf, Option<&ConversationAdapterManifest>)],
    source: &JsonValue,
    extra_roots: &[PathBuf],
) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();

    if let Some(resolved) = resolve_root_allow_missing(manifest_dir) {
        push_unique_root(&mut out, &mut seen, resolved);
    }
    for (wrapper_dir, wrapper_manifest) in wrapper_manifests {
        if let Some(resolved) = resolve_root_allow_missing(wrapper_dir) {
            push_unique_root(&mut out, &mut seen, resolved);
        }
        if let Some(m) = wrapper_manifest {
            for declared in &m.read_roots {
                if validate_declared_read_root(declared).is_ok() {
                    push_safe_expanded_root(&mut out, &mut seen, declared, false);
                }
            }
        }
    }
    if let Some(m) = driver_manifest {
        for declared in &m.read_roots {
            if validate_declared_read_root(declared).is_ok() {
                push_safe_expanded_root(&mut out, &mut seen, declared, false);
            }
        }
    }
    collect_config_paths(source, &mut out, &mut seen);
    for extra in extra_roots {
        if let Some(resolved) = resolve_root_allow_missing(extra) {
            if is_safe_read_root(&resolved)
                || extra == manifest_dir
                || wrapper_manifests.iter().any(|(wd, _)| wd == extra)
            {
                push_unique_root(&mut out, &mut seen, resolved);
            }
        }
    }
    let snapshot = out.clone();
    discover_provider_instance_roots(&snapshot, &mut out, &mut seen);
    out
}

#[cfg(test)]
#[path = "read_roots_tests.rs"]
mod tests;
