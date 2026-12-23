use crate::contracts::InfraResult;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum HostPlatform {
    Macos,
    Windows,
    Linux,
}

impl HostPlatform {
    pub fn current() -> Self {
        #[cfg(target_os = "macos")]
        {
            Self::Macos
        }
        #[cfg(target_os = "windows")]
        {
            Self::Windows
        }
        #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
        {
            Self::Linux
        }
    }
}

#[derive(Debug, Clone)]
pub struct HostDirectories {
    pub home: PathBuf,
    pub config: PathBuf,
    pub local_data: PathBuf,
    pub data: PathBuf,
    pub cache: PathBuf,
    pub workspace: PathBuf,
}

impl HostDirectories {
    // Explicit host/env/process boundary (ADR-0029 T05).
    #[allow(clippy::disallowed_methods)]
    pub fn current() -> InfraResult<Self> {
        let base_dirs = directories::BaseDirs::new();
        let home = base_dirs
            .as_ref()
            .map(|b| b.home_dir().to_path_buf())
            .or_else(dirs::home_dir)
            .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
            .ok_or_else(|| {
                crate::contracts::InfraError::NotFound("无法确定用户基本目录".to_string())
            })?;

        let config = base_dirs
            .as_ref()
            .map(|b| b.config_dir().to_path_buf())
            .or_else(dirs::config_dir)
            .or_else(|| std::env::var_os("APPDATA").map(PathBuf::from))
            .unwrap_or_else(|| {
                #[cfg(target_os = "windows")]
                {
                    home.join("AppData").join("Roaming")
                }
                #[cfg(not(target_os = "windows"))]
                {
                    home.join(".config")
                }
            });

        let local_data = base_dirs
            .as_ref()
            .map(|b| b.data_local_dir().to_path_buf())
            .or_else(dirs::data_local_dir)
            .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from))
            .unwrap_or_else(|| {
                #[cfg(target_os = "windows")]
                {
                    home.join("AppData").join("Local")
                }
                #[cfg(target_os = "macos")]
                {
                    home.join("Library").join("Application Support")
                }
                #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
                {
                    home.join(".local").join("share")
                }
            });

        let data = base_dirs
            .as_ref()
            .map(|b| b.data_dir().to_path_buf())
            .or_else(dirs::data_dir)
            .unwrap_or_else(|| {
                #[cfg(target_os = "windows")]
                {
                    config.clone()
                }
                #[cfg(not(target_os = "windows"))]
                {
                    local_data.clone()
                }
            });

        let cache = base_dirs
            .as_ref()
            .map(|b| b.cache_dir().to_path_buf())
            .or_else(dirs::cache_dir)
            .unwrap_or_else(|| {
                #[cfg(target_os = "windows")]
                {
                    home.join("AppData").join("Local")
                }
                #[cfg(target_os = "macos")]
                {
                    home.join("Library").join("Caches")
                }
                #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
                {
                    home.join(".cache")
                }
            });

        let workspace = std::env::current_dir()
            .map_err(|error| crate::contracts::InfraError::External(error.to_string()))?;

        Ok(Self {
            home,
            config,
            local_data,
            data,
            cache,
            workspace,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredPath(String);

impl StoredPath {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedPath(PathBuf);

impl ResolvedPath {
    pub fn as_path(&self) -> &Path {
        &self.0
    }

    pub fn into_path_buf(self) -> PathBuf {
        self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayPath(String);

impl DisplayPath {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PathAnchor {
    Home,
    Config,
    LocalData,
    Data,
    Cache,
    Workspace,
    Absolute,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PathSpec {
    anchor: PathAnchor,
    value: String,
}

#[derive(Debug, Clone)]
pub struct HostPathResolver {
    platform: HostPlatform,
    directories: HostDirectories,
}

impl HostPathResolver {
    pub fn current() -> InfraResult<Self> {
        Ok(Self::new(
            HostPlatform::current(),
            HostDirectories::current()?,
        ))
    }

    pub fn new(platform: HostPlatform, directories: HostDirectories) -> Self {
        Self {
            platform,
            directories,
        }
    }

    pub fn normalize_input(&self, raw: &str) -> InfraResult<StoredPath> {
        let spec = self.parse(raw)?;
        if spec.anchor == PathAnchor::Absolute {
            for (anchor, directory) in [
                ("@cache", &self.directories.cache),
                ("@config", &self.directories.config),
                ("@local-data", &self.directories.local_data),
                ("@data", &self.directories.data),
            ] {
                if self.same_directory(directory, &self.directories.home) {
                    continue;
                }
                if let Some(relative) = self.strip_directory_prefix(&spec.value, directory) {
                    return Ok(StoredPath(format_anchored(anchor, &relative)));
                }
            }
            if let Some(relative) = self.strip_directory_prefix(&spec.value, &self.directories.home)
            {
                return Ok(StoredPath(format_anchored("~", &relative)));
            }
        }
        Ok(StoredPath(self.format_spec(&spec)))
    }

    pub fn resolve(&self, stored: &StoredPath) -> InfraResult<ResolvedPath> {
        let spec = self.parse(stored.as_str())?;
        let path = match spec.anchor {
            PathAnchor::Home => self.join(&self.directories.home, &spec.value),
            PathAnchor::Config => self.join(&self.directories.config, &spec.value),
            PathAnchor::LocalData => self.join(&self.directories.local_data, &spec.value),
            PathAnchor::Data => self.join(&self.directories.data, &spec.value),
            PathAnchor::Cache => self.join(&self.directories.cache, &spec.value),
            PathAnchor::Workspace => {
                let direct = self.join(&self.directories.workspace, &spec.value);
                if direct.exists() {
                    direct
                } else if let Some(parent) = self.directories.workspace.parent() {
                    let parent_candidate = self.join(parent, &spec.value);
                    if parent_candidate.exists() {
                        parent_candidate
                    } else {
                        direct
                    }
                } else {
                    direct
                }
            }
            PathAnchor::Absolute => PathBuf::from(spec.value),
        };
        Ok(ResolvedPath(path))
    }

    pub fn display(&self, stored: &StoredPath) -> InfraResult<DisplayPath> {
        let resolved = self.resolve(stored)?;
        if let Some(relative) = self.strip_directory_prefix(
            &resolved.as_path().to_string_lossy(),
            &self.directories.home,
        ) {
            return Ok(DisplayPath(format_anchored("~", &relative)));
        }
        Ok(DisplayPath(
            self.portable_text(&resolved.as_path().to_string_lossy()),
        ))
    }

    fn parse(&self, raw: &str) -> InfraResult<PathSpec> {
        let raw = raw.trim();
        if raw.is_empty() {
            return Err(crate::contracts::InfraError::Validation(
                "path must not be empty".to_string(),
            ));
        }

        for (prefix, anchor) in [
            ("~", PathAnchor::Home),
            ("@config", PathAnchor::Config),
            ("@local-data", PathAnchor::LocalData),
            ("@data", PathAnchor::Data),
            ("@cache", PathAnchor::Cache),
            ("%USERPROFILE%", PathAnchor::Home),
            ("%APPDATA%", PathAnchor::Config),
            ("%LOCALAPPDATA%", PathAnchor::LocalData),
        ] {
            if let Some(relative) = strip_anchor(raw, prefix) {
                return Ok(PathSpec {
                    anchor,
                    value: self.portable_relative_text(relative),
                });
            }
        }

        if Path::new(raw).is_absolute()
            || raw.starts_with('/')
            || looks_like_windows_absolute_path(raw)
        {
            return Ok(PathSpec {
                anchor: PathAnchor::Absolute,
                value: self.host_text(raw),
            });
        }

        Ok(PathSpec {
            anchor: PathAnchor::Workspace,
            value: self.portable_relative_text(raw),
        })
    }

    fn format_spec(&self, spec: &PathSpec) -> String {
        match spec.anchor {
            PathAnchor::Home => format_anchored("~", &spec.value),
            PathAnchor::Config => format_anchored("@config", &spec.value),
            PathAnchor::LocalData => format_anchored("@local-data", &spec.value),
            PathAnchor::Data => format_anchored("@data", &spec.value),
            PathAnchor::Cache => format_anchored("@cache", &spec.value),
            PathAnchor::Workspace | PathAnchor::Absolute => self.portable_text(&spec.value),
        }
    }

    fn join(&self, base: &Path, relative: &str) -> PathBuf {
        if relative.is_empty() {
            return base.to_path_buf();
        }
        if self.platform == HostPlatform::Windows {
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

    fn strip_directory_prefix(&self, path: &str, directory: &Path) -> Option<String> {
        let directory_str = directory.to_str()?;
        let path = self.portable_text(path);
        let directory = self.portable_text(directory_str);
        let comparison_path = self.comparison_text(&path);
        let comparison_directory = self.comparison_text(directory.trim_end_matches('/'));
        if comparison_path == comparison_directory {
            return Some(String::new());
        }
        let prefix = format!("{comparison_directory}/");
        comparison_path
            .starts_with(&prefix)
            .then(|| path[prefix.len()..].to_string())
    }

    fn comparison_text(&self, value: &str) -> String {
        if self.platform == HostPlatform::Windows {
            value.to_ascii_lowercase()
        } else {
            value.to_string()
        }
    }

    fn same_directory(&self, left: &Path, right: &Path) -> bool {
        crate::host::host_filesystem::HostFilesystem::new(self.platform).same_path(left, right)
    }

    fn host_text(&self, value: &str) -> String {
        if self.platform == HostPlatform::Windows {
            value.replace('/', "\\")
        } else {
            value.to_string()
        }
    }

    fn portable_text(&self, value: &str) -> String {
        value.replace('\\', "/")
    }

    fn portable_relative_text(&self, value: &str) -> String {
        self.portable_text(value)
            .trim_start_matches('/')
            .trim_end_matches('/')
            .to_string()
    }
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
    if relative.is_empty() {
        anchor.to_string()
    } else {
        format!("{anchor}/{}", relative.trim_start_matches('/'))
    }
}

fn looks_like_windows_absolute_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    path.starts_with("\\\\")
        || path.starts_with("//")
        || (bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'\\' | b'/'))
}

/// Resolves the shared host directory used for internal agent run workspaces.
// Reads `ASSETIWEAVE_AGENT_RUNS_DIR` / `ASSETIWEAVE_HOME` host path overrides.
#[allow(clippy::disallowed_methods)]
pub fn resolve_agent_execution_workspace_root() -> PathBuf {
    if let Ok(override_dir) = std::env::var("ASSETIWEAVE_AGENT_RUNS_DIR") {
        let trimmed = override_dir.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    if let Ok(assetiweave_home) = std::env::var("ASSETIWEAVE_HOME") {
        let trimmed = assetiweave_home.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed).join("agent-runs");
        }
    }
    dirs::home_dir()
        .map(|home| home.join(".assetiweave").join("agent-runs"))
        .unwrap_or_else(|| std::env::temp_dir().join(".assetiweave").join("agent-runs"))
}

pub fn agent_execution_workspace_root(_db_path: &Path) -> String {
    resolve_agent_execution_workspace_root()
        .to_string_lossy()
        .to_string()
}

// Reads host home environment variables to redact absolute user paths from error messages.
#[allow(clippy::disallowed_methods)]
pub fn host_home_env_paths() -> Vec<String> {
    ["HOME", "USERPROFILE"]
        .into_iter()
        .filter_map(|key| std::env::var(key).ok())
        .filter(|value| !value.trim().is_empty())
        .collect()
}

#[cfg(test)]
#[path = "host_paths_tests.rs"]
mod tests;
