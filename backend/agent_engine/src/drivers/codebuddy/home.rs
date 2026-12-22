//! CodeBuddy configuration-directory layout and thin overlay materialization.
//!
//! A managed CodeBuddy account must never overwrite the machine's default `codebuddy` sign-in,
//! yet its sessions and mounted Skills have to stay in the vendor's own directories. The answer
//! is a **thin overlay**: `CODEBUDDY_CONFIG_DIR` points at a managed directory that contains
//! nothing but single-level symlinks back to the native `projects/` and `skills/`, plus the
//! instance's own private credential files.

use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
};

use agent_contracts::{ProviderInstanceConfig, StorageLayout};
use thiserror::Error;

/// Directory layout mode for a CodeBuddy account instance.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CodeBuddyHomeMode {
    /// Reuse the machine's native `~/.codebuddy` directly without creating an overlay.
    Direct,
    /// Isolate credentials in a thin managed overlay backed by single-layer symlinks.
    AuthOverlay,
}

/// Native entries a thin overlay projects back to the vendor directory.
pub const PROJECTED_NATIVE_ENTRIES: [&str; 2] = ["projects", "skills"];

/// Entries owned privately by the overlay and never linked from the native directory.
pub const PRIVATE_ENTRY_NAMES: [&str; 2] = ["auth.json", ".credentials.json"];

/// Resolved directory layout for one CodeBuddy account instance.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CodeBuddyHomeLayout {
    /// Whether this instance runs directly on the native home or through an auth overlay.
    pub mode: CodeBuddyHomeMode,
    /// The vendor's own configuration directory (sessions and mounted Skills live here).
    pub native_config_dir: PathBuf,
    /// The thin overlay handed to the child as `CODEBUDDY_CONFIG_DIR` in [`CodeBuddyHomeMode::AuthOverlay`].
    pub overlay_dir: PathBuf,
    /// Identity shared by instances that can switch accounts in place.
    pub continuation_key: String,
}

impl CodeBuddyHomeLayout {
    /// Directory handed to the CodeBuddy process as `CODEBUDDY_CONFIG_DIR`.
    pub fn process_config_dir(&self) -> &Path {
        &self.overlay_dir
    }

    /// True when two instances can switch accounts inside one live thread.
    pub fn is_in_place_compatible_with(&self, other: &Self) -> bool {
        self.continuation_key == other.continuation_key
    }
}

/// Layout resolution or materialization failure.
#[derive(Debug, Error)]
pub enum CodeBuddyHomeError {
    #[error(
        "CodeBuddy overlay '{overlay}' must be different from the native config dir '{native}'"
    )]
    PathConflict { native: PathBuf, overlay: PathBuf },
    #[error(
        "CodeBuddy overlay entry '{entry}' at '{link}' already exists and is not a symlink. \
         The overlay looks like a copied config dir; delete its contents and retry so sessions \
         stay in the native directory."
    )]
    EntryConflict {
        entry: String,
        link: PathBuf,
        target: PathBuf,
    },
    #[error(
        "CodeBuddy overlay credential '{entry}' at '{path}' must be a real file, not a symlink."
    )]
    PrivateEntrySymlink { entry: String, path: PathBuf },
    #[error("CodeBuddy home filesystem operation failed for '{path}': {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error(
        "CodeBuddy managed overlay directory '{path}' is not a real directory. It was replaced \
         by a link or a file; delete it and retry so credentials stay inside this instance's own \
         tree."
    )]
    ManagedDirectoryNotPrivate { path: PathBuf },
}

fn io_error(path: &Path, source: io::Error) -> CodeBuddyHomeError {
    CodeBuddyHomeError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// Expands ADR-0020 portable anchors against `home` without canonicalization.
///
/// This is the driver-side anchor contract: `@config` / `@local-data` / `@data` / `@cache`
/// resolve under `~/.assetiweave/`, identical to `agent_providers::PathAnchors`.
pub fn expand_portable_path(value: &str, home: &Path) -> PathBuf {
    let trimmed = value.trim();
    if trimmed == "~" {
        return home.to_path_buf();
    }
    if let Some(rest) = trimmed.strip_prefix("~/") {
        return home.join(rest);
    }
    for (anchor, segment) in [
        ("@config", "config"),
        ("@local-data", "local-data"),
        ("@data", "data"),
        ("@cache", "cache"),
    ] {
        if let Some(rest) = trimmed.strip_prefix(anchor) {
            return home
                .join(".assetiweave")
                .join(segment)
                .join(rest.trim_start_matches('/'));
        }
    }
    PathBuf::from(trimmed)
}

/// Resolves the native config directory and the thin overlay for `config`.
///
/// * `shared_home_dir` (or its absence) decides the native directory, defaulting to `~/.codebuddy`.
/// * `isolated_dir` decides the overlay, defaulting to
///   `@local-data/provider-accounts/codebuddy/<instance_id>`.
pub fn resolve_codebuddy_home_layout(
    config: &ProviderInstanceConfig,
    host_home: &Path,
) -> CodeBuddyHomeLayout {
    let native_config_dir = config
        .shared_home_dir
        .as_ref()
        .map(|path| expand_portable_path(path.as_str(), host_home))
        .unwrap_or_else(|| host_home.join(".codebuddy"));

    let mode = match config.storage_layout {
        StorageLayout::NativePrimary => CodeBuddyHomeMode::Direct,
        StorageLayout::AuthOverlay | StorageLayout::IsolatedData => CodeBuddyHomeMode::AuthOverlay,
    };

    let overlay_dir = match mode {
        CodeBuddyHomeMode::Direct => native_config_dir.clone(),
        CodeBuddyHomeMode::AuthOverlay => config
            .isolated_dir
            .as_ref()
            .map(|path| expand_portable_path(path.as_str(), host_home))
            .unwrap_or_else(|| {
                host_home
                    .join(".assetiweave")
                    .join("local-data")
                    .join("provider-accounts")
                    .join("codebuddy")
                    .join(config.instance_id.as_str())
            }),
    };

    CodeBuddyHomeLayout {
        mode,
        continuation_key: format!("codebuddy:home:{}", native_config_dir.display()),
        native_config_dir,
        overlay_dir,
    }
}

fn create_dir(path: &Path) -> Result<(), CodeBuddyHomeError> {
    fs::create_dir_all(path).map_err(|error| io_error(path, error))
}

/// Creates the app-owned overlay directory at `0700`.
///
/// Never applied to the native config directory: chmod-ing the vendor's own directory would
/// mutate the user's install. An overlay a previous process replaced with a link is refused
/// rather than followed, because following it would make every later `0600` credential write
/// land inside someone else's tree.
fn create_private_dir(path: &Path) -> Result<(), CodeBuddyHomeError> {
    create_dir(path)?;
    let metadata = fs::symlink_metadata(path).map_err(|error| io_error(path, error))?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(CodeBuddyHomeError::ManagedDirectoryNotPrivate {
            path: path.to_path_buf(),
        });
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))
            .map_err(|error| io_error(path, error))?;
    }
    Ok(())
}

#[cfg(unix)]
fn create_symlink(target: &Path, link: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(windows)]
fn create_symlink(target: &Path, link: &Path) -> io::Result<()> {
    if target.is_dir() {
        std::os::windows::fs::symlink_dir(target, link)
    } else {
        std::os::windows::fs::symlink_file(target, link)
    }
}

enum LinkState {
    Missing,
    NotSymlink,
    Symlink(PathBuf),
}

fn read_link_state(link: &Path) -> Result<LinkState, CodeBuddyHomeError> {
    match fs::symlink_metadata(link) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(LinkState::Missing),
        Err(error) => Err(io_error(link, error)),
        Ok(metadata) if !metadata.file_type().is_symlink() => Ok(LinkState::NotSymlink),
        Ok(_) => fs::read_link(link)
            .map(LinkState::Symlink)
            .map_err(|error| io_error(link, error)),
    }
}

fn remove_path(path: &Path) -> Result<(), CodeBuddyHomeError> {
    let metadata = fs::symlink_metadata(path).map_err(|error| io_error(path, error))?;
    if metadata.is_dir() && !metadata.file_type().is_symlink() {
        fs::remove_dir_all(path).map_err(|error| io_error(path, error))
    } else {
        fs::remove_file(path).map_err(|error| io_error(path, error))
    }
}

/// Links `target` at `link`, refusing to silently take over a real directory or file.
///
/// A non-symlink entry means the overlay is a copied config directory, which would fork the
/// session history; that is a structured conflict, never a silent repair.
fn ensure_symlink(entry: &str, target: &Path, link: &Path) -> Result<(), CodeBuddyHomeError> {
    match read_link_state(link)? {
        LinkState::Missing => create_symlink(target, link).map_err(|error| io_error(link, error)),
        LinkState::Symlink(existing) => {
            let resolved = if existing.is_absolute() {
                existing
            } else {
                link.parent().unwrap_or(Path::new(".")).join(existing)
            };
            if resolved == target {
                Ok(())
            } else {
                remove_path(link)?;
                create_symlink(target, link).map_err(|error| io_error(link, error))
            }
        }
        LinkState::NotSymlink => Err(CodeBuddyHomeError::EntryConflict {
            entry: entry.to_string(),
            link: link.to_path_buf(),
            target: target.to_path_buf(),
        }),
    }
}

/// Builds the thin overlay and validates that credentials stay private.
///
/// The native directory and the overlay must differ; the overlay projects only the native
/// entries and rejects a private credential that is a symlink (which would hand one instance's
/// sign-in to another).
pub fn materialize_codebuddy_overlay(
    layout: &CodeBuddyHomeLayout,
) -> Result<(), CodeBuddyHomeError> {
    if layout.mode == CodeBuddyHomeMode::Direct {
        return Ok(());
    }
    if layout.overlay_dir == layout.native_config_dir {
        return Err(CodeBuddyHomeError::PathConflict {
            native: layout.native_config_dir.clone(),
            overlay: layout.overlay_dir.clone(),
        });
    }

    create_dir(&layout.native_config_dir)?;
    create_private_dir(&layout.overlay_dir)?;

    let mut entries: BTreeSet<String> = PROJECTED_NATIVE_ENTRIES
        .iter()
        .map(|name| name.to_string())
        .collect();
    for entry in fs::read_dir(&layout.native_config_dir)
        .map_err(|error| io_error(&layout.native_config_dir, error))?
    {
        let entry = entry.map_err(|error| io_error(&layout.native_config_dir, error))?;
        let name = entry.file_name().to_string_lossy().to_string();
        if !PRIVATE_ENTRY_NAMES.contains(&name.as_str()) {
            entries.insert(name);
        }
    }

    for entry in entries {
        if PRIVATE_ENTRY_NAMES.contains(&entry.as_str()) {
            continue;
        }
        ensure_symlink(
            &entry,
            &layout.native_config_dir.join(&entry),
            &layout.overlay_dir.join(&entry),
        )?;
    }

    for private in PRIVATE_ENTRY_NAMES {
        let path = layout.overlay_dir.join(private);
        if matches!(read_link_state(&path)?, LinkState::Symlink(_)) {
            return Err(CodeBuddyHomeError::PrivateEntrySymlink {
                entry: private.to_string(),
                path,
            });
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "home_tests.rs"]
mod tests;
