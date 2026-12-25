//! Managed Antigravity runtime resolution and shared-runtime leases.
//!
//! Several Google-account instances share a single downloaded Antigravity binary. Removing that
//! binary while any instance still owns a live session would break the session, so removal is
//! refused while a lease is held. Downloading/installing a release is intentionally out of scope.

use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use agent_contracts::ProviderError;
use serde::Deserialize;

use super::platform::AntigravityPlatform;

/// Where a resolved executable came from.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum AntigravityExecutableSource {
    /// Explicit user-configured executable path.
    Override,
    /// Release downloaded and activated by the control plane.
    Managed,
    /// `agy` found on `PATH`.
    Path,
}

/// A resolved Antigravity CLI executable.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AntigravityExecutable {
    pub executable_path: PathBuf,
    pub source: AntigravityExecutableSource,
    pub version: Option<String>,
    pub managed_version_directory: Option<PathBuf>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ActiveReleaseRecord {
    release_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct InstalledReleaseRecord {
    release_id: String,
    version: String,
    executable: InstalledExecutable,
}

#[derive(Debug, Deserialize)]
struct InstalledExecutable {
    name: String,
    bytes: u64,
}

const RELEASE_RECORD: &str = ".install-complete.json";
const ACTIVE_RECORD: &str = "active.json";
const MAX_RECORD_BYTES: u64 = 8 * 1024;

fn installation_error(action: &str, detail: impl Into<String>) -> ProviderError {
    ProviderError::RuntimeUnavailable {
        message: format!("{action}: {}", detail.into()),
    }
}

/// Returns true when `path` resolves (through symlinks) to an executable file.
///
/// Homebrew exposes its CLIs as links (`/opt/homebrew/bin/agy` →
/// `…/Caskroom/…/.homebrew-command-wrappers/agy`), so following the link is required to
/// recognise a real installation. Removal of an app-owned runtime never goes through this
/// predicate: `ManagedRoot` refuses to cross a link, so following here cannot widen a
/// delete boundary.
fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn read_record<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T, ProviderError> {
    let metadata = fs::symlink_metadata(path).map_err(|error| {
        installation_error(
            "Could not read the managed Antigravity runtime",
            format!("{}: {error}", path.display()),
        )
    })?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(installation_error(
            "Could not read the managed Antigravity runtime",
            format!("{} is not a real file", path.display()),
        ));
    }
    if metadata.len() > MAX_RECORD_BYTES {
        return Err(installation_error(
            "Could not read the managed Antigravity runtime",
            format!("{} is unexpectedly large", path.display()),
        ));
    }
    let contents = fs::read(path).map_err(|error| {
        installation_error(
            "Could not read the managed Antigravity runtime",
            format!("{}: {error}", path.display()),
        )
    })?;
    serde_json::from_slice(&contents).map_err(|error| {
        installation_error(
            "The managed Antigravity runtime record is invalid",
            error.to_string(),
        )
    })
}

#[derive(Debug, Default)]
struct LeaseState {
    counts: HashMap<PathBuf, usize>,
}

/// Shared lease on one managed runtime release.
///
/// Dropping the lease releases the runtime for removal.
pub struct AntigravityRuntimeLease {
    directory: Option<PathBuf>,
    leases: Arc<Mutex<LeaseState>>,
}

impl std::fmt::Debug for AntigravityRuntimeLease {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AntigravityRuntimeLease")
            .field("directory", &self.directory)
            .finish()
    }
}

impl Drop for AntigravityRuntimeLease {
    fn drop(&mut self) {
        let Some(directory) = self.directory.as_ref() else {
            return;
        };
        let mut leases = self
            .leases
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(count) = leases.counts.get_mut(directory) {
            *count -= 1;
            if *count == 0 {
                leases.counts.remove(directory);
            }
        }
    }
}

/// Resolves managed releases and tracks which releases have live sessions.
#[derive(Clone, Debug, Default)]
pub struct AntigravityInstallation {
    managed_root: PathBuf,
    fallback_search_dirs: Vec<PathBuf>,
    leases: Arc<Mutex<LeaseState>>,
}

impl AntigravityInstallation {
    /// Creates an installation rooted at `<control-plane>/tools/antigravity-acp/<platform>-<arch>`.
    pub fn new(managed_root: PathBuf) -> Self {
        Self {
            managed_root,
            fallback_search_dirs: Vec::new(),
            leases: Arc::default(),
        }
    }

    /// Configures host directories checked when `PATH` does not contain `agy` (for example,
    /// macOS GUI launches started without Homebrew in `PATH`).
    pub fn with_fallback_search_dirs(mut self, dirs: Vec<PathBuf>) -> Self {
        self.fallback_search_dirs = dirs;
        self
    }

    /// Returns standard host binary directories to probe after `PATH`.
    pub fn default_host_search_dirs(platform: AntigravityPlatform) -> Vec<PathBuf> {
        if platform.is_windows() {
            return Vec::new();
        }
        let mut dirs = vec![
            PathBuf::from("/opt/homebrew/bin"),
            PathBuf::from("/usr/local/bin"),
            PathBuf::from("/opt/local/bin"),
        ];
        if let Some(home) = dirs::home_dir() {
            dirs.push(home.join(".local").join("bin"));
        }
        dirs
    }

    /// Returns the managed runtime root.
    pub fn managed_root(&self) -> &Path {
        &self.managed_root
    }

    /// Resolves an override, the active managed release, or `agy` on `PATH` (then fallback dirs).
    pub fn resolve(
        &self,
        override_path: Option<&Path>,
        environment: &BTreeMap<String, String>,
        platform: AntigravityPlatform,
    ) -> Result<AntigravityExecutable, ProviderError> {
        if let Some(override_path) = override_path.filter(|path| !path.as_os_str().is_empty()) {
            if is_executable(override_path) {
                return Ok(AntigravityExecutable {
                    executable_path: override_path.to_path_buf(),
                    source: AntigravityExecutableSource::Override,
                    version: None,
                    managed_version_directory: None,
                });
            }
            return Err(installation_error(
                "resolve",
                "The custom Antigravity executable is missing or not executable.",
            ));
        }
        let active_path = self.managed_root.join(ACTIVE_RECORD);
        if active_path.exists() {
            return self.resolve_managed(&active_path, platform);
        }
        if let Some(found) = find_on_path(environment, platform)
            .or_else(|| find_in_dirs(&self.fallback_search_dirs, platform))
        {
            return Ok(AntigravityExecutable {
                executable_path: found,
                source: AntigravityExecutableSource::Path,
                version: None,
                managed_version_directory: None,
            });
        }
        Err(installation_error(
            "resolve",
            "Antigravity ACP runtime is not installed. Install it or set a custom executable path.",
        ))
    }

    fn resolve_managed(
        &self,
        active_path: &Path,
        platform: AntigravityPlatform,
    ) -> Result<AntigravityExecutable, ProviderError> {
        let active: ActiveReleaseRecord = read_record(active_path)?;
        if active.release_id.len() != 64
            || !active
                .release_id
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        {
            return Err(installation_error(
                "The managed Antigravity runtime record is invalid",
                "active release id is not a SHA-512 prefix",
            ));
        }
        let directory = self.managed_root.join("versions").join(&active.release_id);
        if fs::symlink_metadata(&directory)
            .map(|metadata| metadata.file_type().is_symlink())
            .unwrap_or(false)
        {
            return Err(installation_error(
                "The managed Antigravity runtime is incomplete",
                "the release directory is a link",
            ));
        }
        let record: InstalledReleaseRecord = read_record(&directory.join(RELEASE_RECORD))?;
        if record.release_id != active.release_id || record.version.trim().is_empty() {
            return Err(installation_error(
                "The managed Antigravity runtime record is invalid",
                "release record does not match the active release",
            ));
        }
        if record.executable.name != platform.managed_executable_name() {
            return Err(installation_error(
                "The managed Antigravity runtime is outdated",
                "this release predates the Antigravity CLI",
            ));
        }
        let executable_path = directory.join(&record.executable.name);
        if !is_executable(&executable_path) {
            return Err(installation_error(
                "The managed Antigravity runtime is incomplete",
                "the executable is missing or not executable",
            ));
        }
        if fs::metadata(&executable_path)
            .map(|metadata| metadata.len() != record.executable.bytes)
            .unwrap_or(true)
        {
            return Err(installation_error(
                "The managed Antigravity runtime changed on disk",
                "reinstall it before launching",
            ));
        }
        Ok(AntigravityExecutable {
            executable_path,
            source: AntigravityExecutableSource::Managed,
            version: Some(record.version),
            managed_version_directory: Some(directory),
        })
    }

    /// Acquires a shared lease so the managed release cannot be removed mid-session.
    pub fn acquire(
        &self,
        override_path: Option<&Path>,
        environment: &BTreeMap<String, String>,
        platform: AntigravityPlatform,
    ) -> Result<(AntigravityExecutable, AntigravityRuntimeLease), ProviderError> {
        let executable = self.resolve(override_path, environment, platform)?;
        let directory = executable.managed_version_directory.clone();
        if let Some(directory) = directory.as_ref() {
            let mut leases = self
                .leases
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *leases.counts.entry(directory.clone()).or_default() += 1;
        }
        Ok((
            executable,
            AntigravityRuntimeLease {
                directory,
                leases: Arc::clone(&self.leases),
            },
        ))
    }

    /// Returns the number of live leases held for managed releases.
    pub fn active_lease_count(&self) -> usize {
        self.leases
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .counts
            .values()
            .copied()
            .sum()
    }

    /// Removes the managed runtime tree, refusing while any session still holds a lease.
    pub fn remove_managed_runtime(&self) -> Result<(), ProviderError> {
        if self.active_lease_count() > 0 {
            return Err(installation_error(
                "remove",
                "Stop Antigravity sessions and sign-in flows before removing its managed runtime.",
            ));
        }
        match fs::remove_dir_all(&self.managed_root) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(installation_error(
                "remove",
                format!(
                    "could not remove the managed Antigravity runtime {}: {error}",
                    self.managed_root.display()
                ),
            )),
        }
    }
}

fn find_in_dirs(dirs: &[PathBuf], platform: AntigravityPlatform) -> Option<PathBuf> {
    for entry in dirs {
        if entry.as_os_str().is_empty() {
            continue;
        }
        for name in platform.executable_names() {
            let candidate = entry.join(name);
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

fn find_on_path(
    environment: &BTreeMap<String, String>,
    platform: AntigravityPlatform,
) -> Option<PathBuf> {
    let path_value = environment
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case("PATH"))
        .map(|(_, value)| value.as_str())?;
    let dirs: Vec<PathBuf> = std::env::split_paths(path_value).collect();
    find_in_dirs(&dirs, platform)
}

/// Builds the managed runtime root used by the control plane.
pub fn managed_runtime_root(
    state_dir: &Path,
    platform: AntigravityPlatform,
    architecture: &str,
) -> PathBuf {
    state_dir
        .join("tools")
        .join("antigravity-acp")
        .join(format!("{platform:?}-{architecture}").to_lowercase())
}

#[cfg(test)]
#[path = "installation_tests.rs"]
mod tests;
