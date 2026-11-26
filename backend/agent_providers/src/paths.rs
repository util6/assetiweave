//! ADR-0020 portable path anchors and control-plane filesystem locations.
//!
//! All persisted directory/binary columns store anchored strings such as
//! `~/...`, `@config/...`, `@local-data/...`, `@data/...`, or `@cache/...`.
//! Reads expand anchors against the current host before any filesystem I/O.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use agent_contracts::PortablePath;

use crate::error::ProviderServiceError;

const HOME_ANCHOR: &str = "~";
/// Host directory roots used to fold and expand portable anchors.
#[derive(Clone, Debug)]
pub struct PathAnchors {
    pub home: PathBuf,
    pub config: PathBuf,
    pub local_data: PathBuf,
    pub data: PathBuf,
    pub cache: PathBuf,
}

impl PathAnchors {
    /// Resolves the current host's directory roots.
    pub fn current() -> Self {
        let base_dirs = directories::BaseDirs::new();
        let home = base_dirs
            .as_ref()
            .map(|b| b.home_dir().to_path_buf())
            .or_else(dirs::home_dir)
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
            .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("/"));

        let config = base_dirs
            .as_ref()
            .map(|b| b.config_dir().to_path_buf())
            .or_else(dirs::config_dir)
            .unwrap_or_else(|| home.join(".config"));
        let local_data = base_dirs
            .as_ref()
            .map(|b| b.data_local_dir().to_path_buf())
            .or_else(dirs::data_local_dir)
            .unwrap_or_else(|| {
                if cfg!(target_os = "macos") {
                    home.join("Library").join("Application Support")
                } else {
                    home.join(".local").join("share")
                }
            });
        let data = base_dirs
            .as_ref()
            .map(|b| b.data_dir().to_path_buf())
            .or_else(dirs::data_dir)
            .unwrap_or_else(|| local_data.clone());
        let cache = base_dirs
            .as_ref()
            .map(|b| b.cache_dir().to_path_buf())
            .or_else(dirs::cache_dir)
            .unwrap_or_else(|| home.join(".cache"));

        Self {
            home,
            config,
            local_data,
            data,
            cache,
        }
    }

    /// Folds an absolute (or already anchored) path into an ADR-0020 anchor string.
    pub fn fold(&self, path: &Path) -> String {
        let raw = path.to_string_lossy();
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return String::new();
        }

        if let Some(normalized) = normalize_existing_anchor(trimmed) {
            return normalized;
        }

        for (anchor, base) in [
            ("@cache", &self.cache),
            ("@config", &self.config),
            ("@local-data", &self.local_data),
            ("@data", &self.data),
            (HOME_ANCHOR, &self.home),
        ] {
            if let Ok(relative) = path.strip_prefix(base) {
                return join_anchor(anchor, &relative_path_text(relative));
            }
        }

        normalize_plain_path(trimmed)
    }

    /// Folds a path into a validated [`PortablePath`].
    pub fn fold_portable(&self, path: &Path) -> Result<PortablePath, ProviderServiceError> {
        let folded = self.fold(path);
        if folded.is_empty() {
            return Err(ProviderServiceError::invalid("portable path is empty"));
        }
        Ok(PortablePath::parse(folded)?)
    }

    /// Expands an anchored path against this host. Legacy absolute paths pass through.
    pub fn expand(&self, portable: &str) -> PathBuf {
        let trimmed = portable.trim();
        if trimmed.is_empty() {
            return PathBuf::new();
        }
        for (prefix, base) in [
            ("%LOCALAPPDATA%", &self.local_data),
            ("%APPDATA%", &self.config),
            ("%USERPROFILE%", &self.home),
            ("@local-data", &self.local_data),
            ("@config", &self.config),
            ("@data", &self.data),
            ("@cache", &self.cache),
            (HOME_ANCHOR, &self.home),
        ] {
            if let Some(rest) = strip_component_prefix(trimmed, prefix) {
                let mut expanded = base.clone();
                for segment in rest
                    .split('/')
                    .filter(|part| !part.is_empty() && *part != ".")
                {
                    expanded.push(segment);
                }
                return expanded;
            }
        }
        PathBuf::from(trimmed.replace('\\', "/"))
    }

    /// Expands an optional portable path.
    pub fn expand_opt(&self, portable: Option<&PortablePath>) -> Option<PathBuf> {
        portable
            .map(|path| self.expand(path.as_str()))
            .filter(|path| !path.as_os_str().is_empty())
    }
}

fn strip_component_prefix<'a>(raw: &'a str, prefix: &str) -> Option<&'a str> {
    if raw == prefix {
        return Some("");
    }
    raw.strip_prefix(prefix)
        .filter(|rest| rest.starts_with('/') || rest.starts_with('\\'))
}

fn normalize_existing_anchor(raw: &str) -> Option<String> {
    if raw == "~"
        || raw == "@config"
        || raw == "@local-data"
        || raw == "@data"
        || raw == "@cache"
        || raw == "%USERPROFILE%"
        || raw == "%APPDATA%"
        || raw == "%LOCALAPPDATA%"
    {
        return Some(canonical_anchor(raw).to_string());
    }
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
        if let Some(rest) = strip_component_prefix(raw, prefix) {
            return Some(join_anchor(
                canonical_anchor(prefix),
                &relative_path_text(Path::new(rest)),
            ));
        }
    }
    None
}

fn canonical_anchor(prefix: &str) -> &str {
    match prefix {
        "%USERPROFILE%" => HOME_ANCHOR,
        "%APPDATA%" => "@config",
        "%LOCALAPPDATA%" => "@local-data",
        other => other,
    }
}

fn join_anchor(anchor: &str, relative: &str) -> String {
    if relative.is_empty() {
        anchor.to_string()
    } else {
        format!("{anchor}/{relative}")
    }
}

fn relative_path_text(relative: &Path) -> String {
    let text = relative.to_string_lossy().replace('\\', "/");
    text.trim_matches('/').to_string()
}

fn normalize_plain_path(raw: &str) -> String {
    let unified = raw.replace('\\', "/");
    let mut result = String::with_capacity(unified.len());
    let mut previous_separator = false;
    for (index, ch) in unified.chars().enumerate() {
        if ch == '/' {
            if !previous_separator || index == 0 {
                result.push('/');
            }
            previous_separator = true;
        } else {
            result.push(ch);
            previous_separator = false;
        }
    }
    while result.len() > 1 && result.ends_with('/') {
        result.pop();
    }
    result
}

/// Control-plane storage locations with environment overrides for test sandboxes.
#[derive(Clone, Debug)]
pub struct ControlPlanePaths {
    pub home_dir: PathBuf,
    pub database_path: PathBuf,
    pub credentials_dir: PathBuf,
    pub managed_runtimes_dir: PathBuf,
    pub model_manifest_cache_path: PathBuf,
}

impl ControlPlanePaths {
    /// Resolves production defaults:
    /// `~/.assetiweave/control_plane.sqlite` and `~/.assetiweave/credentials`.
    pub fn from_env() -> Self {
        Self::resolve(&std::env::vars_os().collect())
    }

    /// Resolves paths from an explicit environment map (trimmed values; empty values ignored).
    pub fn resolve(env: &BTreeMap<std::ffi::OsString, std::ffi::OsString>) -> Self {
        let home_dir = env_string(env, "ASSETIWEAVE_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(default_home_dir);

        let database_path = env_string(env, "ASSETIWEAVE_CONTROL_PLANE_DB")
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir.join("control_plane.sqlite"));
        let credentials_dir = env_string(env, "ASSETIWEAVE_CONTROL_PLANE_CREDENTIALS_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir.join("credentials"));
        let managed_runtimes_dir = env_string(env, "ASSETIWEAVE_CONTROL_PLANE_RUNTIMES_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir.join("runtimes"));
        let model_manifest_cache_path = env_string(env, "ASSETIWEAVE_CONTROL_PLANE_MANIFEST_CACHE")
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir.join("model-manifest.json"));

        Self {
            home_dir,
            database_path,
            credentials_dir,
            managed_runtimes_dir,
            model_manifest_cache_path,
        }
    }

    /// Builds paths rooted at an explicit directory (used by tests).
    pub fn rooted_at(home_dir: impl Into<PathBuf>) -> Self {
        let home_dir = home_dir.into();
        Self {
            database_path: home_dir.join("control_plane.sqlite"),
            credentials_dir: home_dir.join("credentials"),
            managed_runtimes_dir: home_dir.join("runtimes"),
            model_manifest_cache_path: home_dir.join("model-manifest.json"),
            home_dir,
        }
    }
}

fn env_string(env: &BTreeMap<std::ffi::OsString, std::ffi::OsString>, key: &str) -> Option<String> {
    env.get(std::ffi::OsStr::new(key))
        .map(|value| value.to_string_lossy().trim().to_string())
        .filter(|value| !value.is_empty())
}

fn default_home_dir() -> PathBuf {
    let home = PathAnchors::current().home;
    home.join(".assetiweave")
}

#[cfg(test)]
#[path = "paths_tests.rs"]
mod tests;
