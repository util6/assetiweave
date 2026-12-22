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
/// Pre-#421 OS roots, consulted **only** as a read-time fallback.
///
/// Rows folded before the `@` anchors moved under `~/.assetiweave` still mean the OS directory,
/// so an existing row must not silently start pointing at a path that does not exist.
#[derive(Clone, Debug, Default)]
struct LegacyRoots {
    config: Option<PathBuf>,
    local_data: Option<PathBuf>,
    data: Option<PathBuf>,
    cache: Option<PathBuf>,
}

/// Host directory roots used to fold and expand portable anchors.
///
/// Only [`PathAnchors::home`] is the real OS home. The four `@` anchors are app-owned roots
/// under `~/.assetiweave`, unified with the driver-side expansion.
#[derive(Clone, Debug)]
pub struct PathAnchors {
    pub home: PathBuf,
    pub config: PathBuf,
    pub local_data: PathBuf,
    pub data: PathBuf,
    pub cache: PathBuf,
    /// Pre-#421 OS roots; all-`None` disables the fallback entirely (sandboxes and tests).
    legacy: LegacyRoots,
}

impl PathAnchors {
    /// Resolves the current host's directory roots.
    // Explicit host env boundary: provider path anchor resolution (ADR-0029 T05).
    #[allow(clippy::disallowed_methods)]
    pub fn current() -> Self {
        let base_dirs = directories::BaseDirs::new();
        let home = base_dirs
            .as_ref()
            .map(|b| b.home_dir().to_path_buf())
            .or_else(dirs::home_dir)
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
            .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("/"));

        // `@config` / `@local-data` / `@data` / `@cache` resolve **under `~/.assetiweave`**, the
        // same semantics every engine driver implements (`codex/home.rs`, `claude/home.rs`,
        // `codebuddy/home.rs`, `opencode/home.rs`). Resolving them against the OS's real
        // directories here made the control plane and the drivers expand one anchor string into
        // two different physical paths, so a managed directory could never be materialized.
        //
        // `home` is deliberately untouched: `control_plane.sqlite`, `credentials/` and
        // `runtimes/` all hang off `~/.assetiweave` through the `~` anchor, so this change moves
        // no existing control-plane database or managed runtime directory.
        let app_root = home.join(".assetiweave");
        let config = app_root.join("config");
        let local_data = app_root.join("local-data");
        let data = app_root.join("data");
        let cache = app_root.join("cache");

        // The pre-#421 OS roots are still resolved, but only so [`Self::expand`] can rescue a row
        // that was folded against them before the anchors moved.
        let legacy_local_data = base_dirs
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
        let legacy = LegacyRoots {
            config: base_dirs
                .as_ref()
                .map(|b| b.config_dir().to_path_buf())
                .or_else(dirs::config_dir)
                .or_else(|| Some(home.join(".config"))),
            local_data: Some(legacy_local_data.clone()),
            data: base_dirs
                .as_ref()
                .map(|b| b.data_dir().to_path_buf())
                .or_else(dirs::data_dir)
                .or(Some(legacy_local_data)),
            cache: base_dirs
                .as_ref()
                .map(|b| b.cache_dir().to_path_buf())
                .or_else(dirs::cache_dir)
                .or_else(|| Some(home.join(".cache"))),
        };

        Self {
            home,
            config,
            local_data,
            data,
            cache,
            legacy,
        }
    }

    /// Builds anchors from explicit roots with **no** legacy fallback.
    ///
    /// Used by sandboxes and tests, where a host-dependent fallback would be non-deterministic.
    pub fn rooted(
        home: PathBuf,
        config: PathBuf,
        local_data: PathBuf,
        data: PathBuf,
        cache: PathBuf,
    ) -> Self {
        Self {
            home,
            config,
            local_data,
            data,
            cache,
            legacy: LegacyRoots::default(),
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
    ///
    /// The four `@` anchors prefer the app-owned root under `~/.assetiweave`. A row folded before
    /// that move is rescued by falling back to the pre-#421 OS root, but **only** when the new
    /// path does not exist and the legacy one does — a read-time, one-directional guard that never
    /// overrides a path the app itself has already materialized.
    pub fn expand(&self, portable: &str) -> PathBuf {
        let trimmed = portable.trim();
        if trimmed.is_empty() {
            return PathBuf::new();
        }
        for (prefix, base, legacy) in [
            ("%LOCALAPPDATA%", &self.local_data, None),
            ("%APPDATA%", &self.config, None),
            ("%USERPROFILE%", &self.home, None),
            (
                "@local-data",
                &self.local_data,
                self.legacy.local_data.as_ref(),
            ),
            ("@config", &self.config, self.legacy.config.as_ref()),
            ("@data", &self.data, self.legacy.data.as_ref()),
            ("@cache", &self.cache, self.legacy.cache.as_ref()),
            (HOME_ANCHOR, &self.home, None),
        ] {
            if let Some(rest) = strip_component_prefix(trimmed, prefix) {
                let expanded = join_segments(base, rest);
                if let Some(legacy_base) = legacy {
                    if !expanded.exists() {
                        let legacy_path = join_segments(legacy_base, rest);
                        if legacy_path.exists() {
                            return legacy_path;
                        }
                    }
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

fn join_segments(base: &Path, rest: &str) -> PathBuf {
    let mut expanded = base.to_path_buf();
    for segment in rest
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
    {
        expanded.push(segment);
    }
    expanded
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
