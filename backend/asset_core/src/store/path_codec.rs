use std::path::{Path, PathBuf};

use crate::backend::infrastructure::host_paths::HostPlatform;
use crate::backend::store::{StoreError, StoreResult};

/// Host directory roots and path semantics used to fold/unfold portable anchors.
///
/// Production code resolves this from the current host. Tests can inject a
/// synthetic Windows or Unix context so cross-platform folding and unfolding are
/// verified on any host without touching the real filesystem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathAnchorContext {
    pub platform: HostPlatform,
    pub home: Option<PathBuf>,
    pub config: Option<PathBuf>,
    pub local_data: Option<PathBuf>,
    pub data: Option<PathBuf>,
    pub cache: Option<PathBuf>,
}

impl PathAnchorContext {
    pub fn current() -> Self {
        let base_dirs = directories::BaseDirs::new();
        let home = base_dirs
            .as_ref()
            .map(|b| b.home_dir().to_path_buf())
            .or_else(dirs::home_dir);
        let config = base_dirs
            .as_ref()
            .map(|b| b.config_dir().to_path_buf())
            .or_else(dirs::config_dir);
        let local_data = base_dirs
            .as_ref()
            .map(|b| b.data_local_dir().to_path_buf())
            .or_else(dirs::data_local_dir);
        let data = base_dirs
            .as_ref()
            .map(|b| b.data_dir().to_path_buf())
            .or_else(dirs::data_dir);
        let cache = base_dirs
            .as_ref()
            .map(|b| b.cache_dir().to_path_buf())
            .or_else(dirs::cache_dir);
        Self {
            platform: HostPlatform::current(),
            home,
            config,
            local_data,
            data,
            cache,
        }
    }
}

/// Folds an absolute path to a portable representation (e.g. replacing home with `~`) for storage.
pub fn normalize_path_for_storage(raw: &str) -> StoreResult<String> {
    normalize_path_for_storage_with_context(raw, &PathAnchorContext::current())
}

/// Pure fold helper accepting an injected host context.
pub fn normalize_path_for_storage_with_context(
    raw: &str,
    context: &PathAnchorContext,
) -> StoreResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }

    // Already anchored
    for prefix in [
        "~",
        "@config",
        "@local-data",
        "@data",
        "@cache",
        "%USERPROFILE%",
        "%APPDATA%",
        "%LOCALAPPDATA%",
    ] {
        if let Some(relative) = strip_anchor(trimmed, prefix) {
            let canonical_anchor = match prefix {
                "%USERPROFILE%" => "~",
                "%APPDATA%" => "@config",
                "%LOCALAPPDATA%" => "@local-data",
                other => other,
            };
            return Ok(format_anchored(canonical_anchor, &portable_text(relative)));
        }
    }

    // Try specific non-home directories first if distinct from home
    for (anchor, dir_opt) in [
        ("@cache", context.cache.as_deref()),
        ("@config", context.config.as_deref()),
        ("@local-data", context.local_data.as_deref()),
        ("@data", context.data.as_deref()),
    ] {
        if let Some(dir) = dir_opt {
            if let Some(home_dir) = context.home.as_deref() {
                if same_directory(dir, home_dir, context.platform) {
                    continue;
                }
            }
            if let Some(relative) = strip_directory_prefix(trimmed, dir, context.platform) {
                return Ok(format_anchored(anchor, &relative));
            }
        }
    }

    // Check home directory
    if let Some(home_dir) = context.home.as_deref() {
        if let Some(relative) = strip_directory_prefix(trimmed, home_dir, context.platform) {
            return Ok(format_anchored("~", &relative));
        }
    }

    Ok(portable_text(trimmed))
}

/// Expands a stored path (e.g. beginning with `~`, `@config`, etc.) back to an absolute PathBuf.
pub fn expand_path(raw: &str) -> StoreResult<PathBuf> {
    expand_path_with_context(raw, &PathAnchorContext::current())
}

/// Pure unfold helper accepting an injected host context.
pub fn expand_path_with_context(raw: &str, context: &PathAnchorContext) -> StoreResult<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(PathBuf::new());
    }

    for (prefix, base) in [
        ("~", context.home.as_deref()),
        ("%USERPROFILE%", context.home.as_deref()),
        ("@config", context.config.as_deref()),
        ("%APPDATA%", context.config.as_deref()),
        ("@local-data", context.local_data.as_deref()),
        ("%LOCALAPPDATA%", context.local_data.as_deref()),
        ("@data", context.data.as_deref()),
        ("@cache", context.cache.as_deref()),
    ] {
        if let Some(relative) = strip_anchor(trimmed, prefix) {
            let base = base.ok_or_else(|| {
                StoreError::external(format!("failed to determine base directory for {prefix}"))
            })?;
            return Ok(join_relative(base, relative, context.platform));
        }
    }

    Ok(PathBuf::from(trimmed))
}

fn portable_text(value: &str) -> String {
    let replaced = value.replace('\\', "/");
    if let Some(rest) = replaced.strip_prefix("//?/UNC/") {
        return format!("//{rest}");
    }
    if let Some(rest) = replaced.strip_prefix("//?/") {
        return rest.to_string();
    }
    replaced
}

fn strip_anchor<'a>(raw: &'a str, prefix: &str) -> Option<&'a str> {
    if raw.eq_ignore_ascii_case(prefix) {
        return Some("");
    }
    let suffix = raw.get(prefix.len()..)?;
    raw.get(..prefix.len())
        .is_some_and(|candidate| candidate.eq_ignore_ascii_case(prefix))
        .then_some(suffix)
        .filter(|suffix| suffix.starts_with(['/', '\\']))
        .map(|suffix| suffix.trim_start_matches(['/', '\\']))
}

fn format_anchored(anchor: &str, relative: &str) -> String {
    let clean = relative.trim_start_matches(['/', '\\']);
    if clean.is_empty() {
        anchor.to_string()
    } else {
        format!("{anchor}/{clean}")
    }
}

fn strip_directory_prefix(path: &str, directory: &Path, platform: HostPlatform) -> Option<String> {
    let directory_str = directory.to_str()?;
    let path_portable = portable_text(path);
    let dir_portable = portable_text(directory_str);
    let comp_path = comparison_text(&path_portable, platform);
    let comp_dir = comparison_text(dir_portable.trim_end_matches('/'), platform);

    if comp_path == comp_dir {
        return Some(String::new());
    }
    let prefix = format!("{comp_dir}/");
    comp_path
        .starts_with(&prefix)
        .then(|| path_portable[prefix.len()..].to_string())
}

fn comparison_text(value: &str, platform: HostPlatform) -> String {
    if platform == HostPlatform::Windows {
        value.to_ascii_lowercase()
    } else {
        value.to_string()
    }
}

fn same_directory(left: &Path, right: &Path, platform: HostPlatform) -> bool {
    let left_clean = comparison_text(&portable_text(&left.to_string_lossy()), platform);
    let right_clean = comparison_text(&portable_text(&right.to_string_lossy()), platform);
    left_clean.trim_end_matches('/') == right_clean.trim_end_matches('/')
}

fn join_relative(base: &Path, relative: &str, platform: HostPlatform) -> PathBuf {
    if relative.is_empty() {
        return base.to_path_buf();
    }
    if platform == HostPlatform::Windows {
        if let Some(base_str) = base.to_str() {
            let base = base_str.replace('/', "\\");
            let relative = relative.replace('/', "\\");
            return PathBuf::from(format!(
                "{}\\{}",
                base.trim_end_matches(['\\', '/']),
                relative.trim_start_matches(['\\', '/'])
            ));
        }
    }
    let mut result = base.to_path_buf();
    for part in relative.split(['/', '\\']) {
        if !part.is_empty() {
            result.push(part);
        }
    }
    result
}

#[cfg(test)]
#[path = "path_codec_tests.rs"]
mod tests;
