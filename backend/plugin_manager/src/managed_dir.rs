//! Root-boundary-protected removal of managed version directories.
//!
//! Every market that installs packages lays version directories under a root it
//! owns: `<packages>/<id>/versions/<version>/`. Uninstalling one of them must
//! never turn a caller bug or a hostile path into a recursive delete of anything
//! outside that root. This module is the single primitive for that job, so no
//! surface has to hand-roll `remove_dir_all` plus an ad-hoc prefix check again.
//!
//! Two properties matter and they are enforced in this order:
//!
//! 1. **Boundary before bytes.** The target is rejected while the disk is still
//!    untouched when it contains `..`, names the root itself, or — after
//!    resolving symlinks in every existing segment — lands outside the root.
//!    A returned error therefore always means *zero change*.
//! 2. **Atomic frame.** Removal never deletes in place. The live version
//!    directory is first `rename`d to a sibling quarantine name and only then
//!    recursively deleted. The rename is the atomic step: either the version
//!    directory is gone as one unit, or it is entirely untouched. A crash or I/O
//!    failure during cleanup leaves a regenerable `.plugin-removing-*` tree, not
//!    a half-deleted live version.
//!
//! The vocabulary is deliberately generic — "root", "version directory",
//! "target". Nothing here knows what kind of package a version directory holds.

use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::RegistryError;

/// Prefix of the throwaway sibling a version tree is parked in before deletion.
pub(crate) const REMOVING_PREFIX: &str = ".plugin-removing";

/// A package root under which version directories may be removed.
///
/// The root itself is never removed; the primitive only ever touches strict
/// descendants of it.
#[derive(Debug, Clone)]
pub struct ManagedRoot {
    root: PathBuf,
}

impl ManagedRoot {
    /// Binds the primitive to `root`.
    ///
    /// The root must be absolute (so the boundary cannot shift with the working
    /// directory) but need not exist yet: removing from an absent root is a
    /// no-op rather than an error.
    pub fn new(root: impl Into<PathBuf>) -> Result<Self, RegistryError> {
        let root = normalize(&root.into());
        if !root.is_absolute() {
            return Err(unsafe_path(
                &root,
                "the managed root must be an absolute path",
            ));
        }
        // The root is the fixed container every removal is checked against, so a
        // `..` or `.` segment here would silently move that boundary. Reject it
        // up front, mirroring the per-target rule enforced in `resolve`.
        if root
            .components()
            .any(|component| matches!(component, Component::ParentDir | Component::CurDir))
        {
            return Err(unsafe_path(
                &root,
                "the managed root must not contain `.` or `..`",
            ));
        }
        Ok(Self { root })
    }

    /// The managed root this primitive is bound to.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Removes the version directory at `version`, resolved under this root.
    ///
    /// `version` may be relative to the root or absolute; either way it must end
    /// up strictly inside the root. Returns `true` when a directory was removed
    /// and `false` when nothing existed to remove (idempotent). Every rejection
    /// is raised before the disk is touched, so an error always leaves the tree
    /// exactly as it was.
    pub async fn remove_version_dir(
        &self,
        version: impl AsRef<Path>,
    ) -> Result<bool, RegistryError> {
        let candidate = self.resolve(version.as_ref())?;

        let root_real = match tokio::fs::canonicalize(&self.root).await {
            Ok(path) => path,
            // No root means no managed version directory can exist. Absolute
            // escapes were already refused by `resolve`, so this is a true no-op.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(source) => {
                return Err(RegistryError::Io {
                    path: self.root.clone(),
                    source,
                })
            }
        };

        // Follow every symlink an attacker could have planted in the path and
        // require the physical result to stay strictly inside the root.
        let physical = resolve_existing_prefix(&candidate).await?;
        if physical == root_real || !physical.starts_with(&root_real) {
            return Err(unsafe_path(
                &candidate,
                "the target resolves outside the managed root",
            ));
        }

        match tokio::fs::symlink_metadata(&candidate).await {
            Ok(metadata) => {
                if metadata.file_type().is_symlink() {
                    return Err(unsafe_path(&candidate, "the target must not be a symlink"));
                }
                if !metadata.is_dir() {
                    return Err(unsafe_path(
                        &candidate,
                        "the target exists and is not a directory",
                    ));
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(source) => {
                return Err(RegistryError::Io {
                    path: candidate,
                    source,
                })
            }
        }

        let parent = physical
            .parent()
            .ok_or_else(|| unsafe_path(&candidate, "the target has no parent directory"))?;
        let quarantine = parent.join(format!("{REMOVING_PREFIX}-{}", nonce()));
        tokio::fs::rename(&physical, &quarantine)
            .await
            .map_err(|source| RegistryError::Io {
                path: physical.clone(),
                source,
            })?;
        // The rename above already removed the live version directory atomically.
        // Cleanup is best effort: a leftover quarantine tree is regenerable
        // garbage and never hides a half-deleted, still-runnable version.
        let _ = tokio::fs::remove_dir_all(&quarantine).await;
        Ok(true)
    }

    /// Lexically verifies `candidate` is a normalized, strict descendant of this
    /// root and returns the normalized path.
    ///
    /// This exposes the exact containment rule [`Self::remove_version_dir`]
    /// enforces (`..`/`.`, the root itself and anything outside are refused) so a
    /// caller that only needs to *screen* a path never re-implements it.
    pub fn resolve_strict(&self, candidate: impl AsRef<Path>) -> Result<PathBuf, RegistryError> {
        self.resolve(candidate.as_ref())
    }

    /// Resolves `version` to a normalized absolute path and refuses anything that
    /// is not a strict, lexically-contained descendant of the root.
    fn resolve(&self, version: &Path) -> Result<PathBuf, RegistryError> {
        if !version.is_absolute()
            && version.components().any(|component| {
                matches!(
                    component,
                    Component::Prefix(_)
                        | Component::RootDir
                        | Component::ParentDir
                        | Component::CurDir
                )
            })
        {
            return Err(unsafe_path(
                version,
                "a relative target must stay within the managed root without `.`, `..`, or prefixes",
            ));
        }
        let joined = if version.is_absolute() {
            version.to_path_buf()
        } else {
            self.root.join(version)
        };
        if !joined.is_absolute()
            || joined
                .components()
                .any(|component| matches!(component, Component::ParentDir | Component::CurDir))
        {
            return Err(unsafe_path(
                &joined,
                "the target must be absolute and must not contain `.` or `..`",
            ));
        }
        let candidate = normalize(&joined);
        if candidate == self.root || !candidate.starts_with(&self.root) {
            return Err(unsafe_path(
                &candidate,
                "the target resolves outside the managed root",
            ));
        }
        Ok(candidate)
    }
}

/// Rebuilds `path` from its components, dropping `.` and redundant separators.
///
/// `..` is preserved as a component, but callers reject it before this runs.
fn normalize(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        normalized.push(component.as_os_str());
    }
    normalized
}

/// Canonicalizes the longest existing prefix of `path`, then re-appends the
/// missing tail. Resolves symlinks in every segment that actually exists without
/// requiring the leaf to exist.
async fn resolve_existing_prefix(path: &Path) -> Result<PathBuf, RegistryError> {
    let mut existing = path.to_path_buf();
    let mut missing = Vec::new();
    loop {
        match tokio::fs::symlink_metadata(&existing).await {
            Ok(_) => break,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let Some(name) = existing.file_name().map(|name| name.to_owned()) else {
                    return Err(RegistryError::Io {
                        path: path.to_path_buf(),
                        source: error,
                    });
                };
                missing.push(name);
                match existing.parent() {
                    Some(parent) => existing = parent.to_path_buf(),
                    None => {
                        return Err(RegistryError::Io {
                            path: path.to_path_buf(),
                            source: error,
                        })
                    }
                }
            }
            Err(source) => {
                return Err(RegistryError::Io {
                    path: existing,
                    source,
                })
            }
        }
    }
    let mut resolved =
        tokio::fs::canonicalize(&existing)
            .await
            .map_err(|source| RegistryError::Io {
                path: existing,
                source,
            })?;
    for name in missing.into_iter().rev() {
        resolved.push(name);
    }
    Ok(resolved)
}

/// Builds the structured "refused to touch this path" error.
fn unsafe_path(path: &Path, reason: &str) -> RegistryError {
    RegistryError::ManagedPathUnsafe {
        path: path.to_path_buf(),
        reason: reason.to_string(),
    }
}

/// Monotonic-ish unique suffix for the quarantine name. Deliberately dependency
/// free: pid plus nanoseconds is unique across concurrent removals.
fn nonce() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or_default();
    format!("{}-{nanos}", std::process::id())
}

#[cfg(test)]
#[path = "managed_dir_tests.rs"]
mod tests;
