//! Staging directory plus the atomic "promote or roll back" step.
//!
//! Everything an install writes lives under `<version dir parent>/.plugin-install-staging/<nonce>/`
//! until the payload has been fully extracted and verified. Only then is the
//! payload `rename`d onto the target version directory.
//!
//! The promotion is a two-step dance so a failure in the middle is recoverable:
//!
//! ```text
//! 1. rename(<target>, <backup>)      # previous version is parked, still on disk
//! 2. rename(<payload>, <target>)     # payload becomes the live version
//! 3. remove(<backup>)                # best effort; a leftover is garbage only
//! ```
//!
//! If step 2 fails the backup is renamed back, so the previously installed
//! version keeps running. `rename` on the same filesystem is atomic on every
//! platform we ship, and both source and destination live under the same
//! parent, which is why the staging root is *not* a global temp directory.

use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::RegistryError;

/// Directory (inside the version parent) that holds per-install staging trees.
pub(crate) const STAGING_ROOT_NAME: &str = ".plugin-install-staging";
/// Prefix of the directory a previous version is parked in during promotion.
pub(crate) const PREVIOUS_PREFIX: &str = ".plugin-previous";
/// Name of the downloaded artifact inside a staging tree.
const ARTIFACT_FILE_NAME: &str = "artifact";
/// Name of the extracted payload inside a staging tree.
const PAYLOAD_DIR_NAME: &str = "payload";

/// A per-install scratch tree that lives next to the target version directory.
pub(crate) struct StagingDir {
    root: PathBuf,
    payload: PathBuf,
    artifact: PathBuf,
}

impl StagingDir {
    /// Creates a fresh staging tree for `target`.
    ///
    /// The target's parent is created when missing: a first-time install into
    /// `packages/<id>/versions/<version>` legitimately starts from nothing.
    pub(crate) async fn create(target: &Path) -> Result<Self, RegistryError> {
        let parent = target
            .parent()
            .ok_or_else(|| RegistryError::ArtifactTargetUnsafe {
                path: target.to_path_buf(),
                reason: "target has no parent directory".to_string(),
            })?;
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|source| RegistryError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        let root = parent.join(STAGING_ROOT_NAME).join(nonce());
        let payload = root.join(PAYLOAD_DIR_NAME);
        let artifact = root.join(ARTIFACT_FILE_NAME);
        tokio::fs::create_dir_all(&payload)
            .await
            .map_err(|source| RegistryError::Io {
                path: payload.clone(),
                source,
            })?;
        Ok(Self {
            root,
            payload,
            artifact,
        })
    }

    /// Where the downloaded bytes are written before extraction.
    pub(crate) fn artifact_path(&self) -> &Path {
        &self.artifact
    }

    /// Where the unpacked payload is materialised.
    pub(crate) fn payload_path(&self) -> &Path {
        &self.payload
    }

    /// Removes the whole staging tree. Never fails a caller: a leftover tree is
    /// regenerable garbage, and the target directory is already consistent.
    ///
    /// The shared staging root is removed too when it ends up empty; a
    /// concurrent install still holding a sibling tree makes `remove_dir` fail
    /// harmlessly, which is exactly the behaviour we want.
    pub(crate) async fn remove(&self) {
        let _ = tokio::fs::remove_dir_all(&self.root).await;
        if let Some(parent) = self.root.parent() {
            let _ = tokio::fs::remove_dir(parent).await;
        }
    }
}

/// Promotes `payload` onto `target`, replacing any previous version.
///
/// Returns `true` when a previous version was replaced. On failure the previous
/// version is restored whenever it had been parked, and the returned error says
/// whether that restore succeeded.
pub(crate) async fn commit(payload: &Path, target: &Path) -> Result<bool, RegistryError> {
    let replaced_existing =
        tokio::fs::try_exists(target)
            .await
            .map_err(|source| RegistryError::Io {
                path: target.to_path_buf(),
                source,
            })?;

    if !replaced_existing {
        promote(payload, target, false).await?;
        return Ok(false);
    }

    let backup = backup_path(target);
    tokio::fs::rename(target, &backup).await.map_err(|error| {
        RegistryError::ArtifactSwapFailed {
            path: target.to_path_buf(),
            reason: format!("cannot park the previous version: {error}"),
            rolled_back: false,
        }
    })?;

    if let Err(mut error) = promote(payload, target, true).await {
        if tokio::fs::rename(&backup, target).await.is_err() {
            // Leaving the backup in place keeps the old bytes recoverable even
            // though the promotion failed; say where instead of losing them.
            error = RegistryError::ArtifactSwapFailed {
                path: target.to_path_buf(),
                reason: format!(
                    "cannot restore the previous version; it is parked at {}",
                    backup.display()
                ),
                rolled_back: false,
            };
        }
        return Err(error);
    }

    let _ = tokio::fs::remove_dir_all(&backup).await;
    Ok(true)
}

async fn promote(
    payload: &Path,
    target: &Path,
    parked_previous: bool,
) -> Result<(), RegistryError> {
    #[cfg(test)]
    if faults::take_promotion_failure() {
        return Err(RegistryError::ArtifactSwapFailed {
            path: target.to_path_buf(),
            reason: "injected promotion failure".to_string(),
            rolled_back: parked_previous,
        });
    }
    tokio::fs::rename(payload, target)
        .await
        .map_err(|error| RegistryError::ArtifactSwapFailed {
            path: target.to_path_buf(),
            reason: format!("cannot promote the staged payload: {error}"),
            rolled_back: parked_previous,
        })
}

fn backup_path(target: &Path) -> PathBuf {
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    parent.join(format!("{PREVIOUS_PREFIX}-{}", nonce()))
}

/// Rejects targets a caller must never ask us to replace in place.
///
/// The contract is narrow on purpose: an absolute path with a real parent and a
/// portable final segment. Refusing `/`, `.`, `..` and symlinked targets keeps a
/// caller bug (or a hostile registry entry) from turning an install into a
/// recursive delete of a home directory.
pub(crate) async fn validate_target(target: &Path) -> Result<(), RegistryError> {
    let reject = |reason: &str| {
        Err(RegistryError::ArtifactTargetUnsafe {
            path: target.to_path_buf(),
            reason: reason.to_string(),
        })
    };
    if !target.is_absolute() {
        return reject("target must be an absolute path");
    }
    if target.parent().is_none() {
        return reject("target must not be a filesystem root");
    }
    let Some(name) = target.file_name().and_then(|name| name.to_str()) else {
        return reject("target must end in a UTF-8 directory name");
    };
    if matches!(name, "." | "..") {
        return reject("target must not end in a relative segment");
    }
    if target
        .components()
        .any(|component| !matches!(component, Component::RootDir | Component::Normal(_)))
    {
        return reject("target must not contain `.` or `..` segments");
    }
    match tokio::fs::symlink_metadata(target).await {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() {
                return reject("target must not be a symlink");
            }
            if !metadata.is_dir() {
                return reject("target exists and is not a directory");
            }
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(RegistryError::Io {
            path: target.to_path_buf(),
            source,
        }),
    }
}

/// Monotonic-ish unique suffix. Deliberately dependency free: pid plus
/// nanoseconds is unique across concurrent installs in one process and across
/// two processes racing on the same version directory.
fn nonce() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or_default();
    format!("{}-{nanos}", std::process::id())
}

/// Test-only fault injection: forces the promotion rename to fail so the
/// rollback path is exercised as real behaviour rather than by inspection.
///
/// Thread-local on purpose: `#[tokio::test]` runs a current-thread runtime, so
/// the flag cannot leak into a concurrently running test.
#[cfg(test)]
pub(crate) mod faults {
    use std::cell::Cell;

    thread_local! {
        static FAIL_PROMOTION: Cell<bool> = const { Cell::new(false) };
    }

    /// Arms a single forced promotion failure on this thread.
    pub(crate) fn arm_promotion_failure() {
        FAIL_PROMOTION.with(|flag| flag.set(true));
    }

    pub(super) fn take_promotion_failure() -> bool {
        FAIL_PROMOTION.with(|flag| flag.replace(false))
    }
}

#[cfg(test)]
#[path = "artifact_swap_tests.rs"]
mod tests;
