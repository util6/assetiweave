//! Disposable empty workspaces for handshakes that must not touch a user project.
//!
//! Active probes and dynamic model discovery start a real child process. Running that
//! process inside the user's workspace makes the agent read `AGENTS.md`, pick up project
//! skills and write caches into the repository. Every such handshake therefore runs in a
//! private, empty directory below the application's managed cache root and is removed as
//! soon as the probe finishes — including when the probe fails half way.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

/// Monotonic suffix so concurrent probes never share one directory.
static SCRATCH_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Application-managed cache root for engine-owned scratch state.
///
/// Honours `ASSETIWEAVE_HOME` so the desktop host, the CLI and tests all resolve the same
/// root, then falls back to `~/.assetiweave/cache`, then to the system temp directory.
// Explicit host env boundary: engine scratch cache root (ADR-0029 T05).
#[allow(clippy::disallowed_methods)]
pub fn app_cache_root() -> PathBuf {
    if let Ok(env_home) = std::env::var("ASSETIWEAVE_HOME") {
        let path = PathBuf::from(env_home);
        if !path.as_os_str().is_empty() {
            return path.join("cache");
        }
    }
    dirs::home_dir()
        .map(|home| home.join(".assetiweave").join("cache"))
        .unwrap_or_else(|| std::env::temp_dir().join("assetiweave-cache"))
}

/// One empty scratch directory owned by a single handshake.
///
/// Dropping the value deletes the directory tree (best effort). Cleanup is attached to
/// `Drop` rather than an explicit async call so early returns, `?` operators and panics in
/// the driver cannot leak it.
#[derive(Debug)]
pub struct ProbeScratchDir {
    path: PathBuf,
    owned: bool,
}

impl ProbeScratchDir {
    /// Creates a fresh empty directory below `<cache_root>/probe`.
    ///
    /// Never panics and never propagates a failure: when the managed cache root is not
    /// writable it retries under the system temp directory and finally degrades to the
    /// cache root itself, which leaves the probe runnable with a shared working directory
    /// instead of failing the whole health check.
    pub fn create(cache_root: &Path) -> Self {
        let name = format!(
            "{}-{}",
            std::process::id(),
            SCRATCH_SEQUENCE.fetch_add(1, Ordering::Relaxed)
        );
        let candidates = [
            cache_root.join("probe").join(&name),
            std::env::temp_dir().join("assetiweave-probe").join(&name),
        ];
        for candidate in candidates {
            match fs::create_dir_all(&candidate) {
                Ok(()) => {
                    return Self {
                        path: candidate,
                        owned: true,
                    }
                }
                Err(error) => {
                    tracing::warn!(
                        action = "sandbox.scratch.create_failed",
                        path = %candidate.display(),
                        error = %error,
                        "falling back to another scratch root for this probe"
                    );
                }
            }
        }
        Self {
            path: cache_root.to_path_buf(),
            owned: false,
        }
    }

    /// Returns the directory the child process should run in.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns the working directory as a display string for process spawners.
    pub fn cwd(&self) -> String {
        self.path.to_string_lossy().into_owned()
    }

    /// True when this value created (and will delete) the directory.
    pub fn is_owned(&self) -> bool {
        self.owned
    }
}

impl Drop for ProbeScratchDir {
    fn drop(&mut self) {
        if !self.owned {
            return;
        }
        if let Err(error) = fs::remove_dir_all(&self.path) {
            if error.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!(
                    action = "sandbox.scratch.cleanup_failed",
                    path = %self.path.display(),
                    error = %error,
                    "probe scratch directory was left behind"
                );
            }
        }
    }
}

#[cfg(test)]
#[path = "scratch_tests.rs"]
mod tests;
