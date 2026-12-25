//! AuthOverlay projection for a managed Antigravity profile.
//!
//! `GEMINI_HOME` is handed the overlay, so every entry the child reads must either be private to
//! the instance or a single-layer direct symlink back to the native `~/.gemini` (ADR-0001).
//!
//! # Why `antigravity-acp` is projected one level deeper
//!
//! `~/.gemini/antigravity-acp` holds **both** the instance's credentials and the shared session
//! store:
//!
//! * private — `acp_token.json`, `antigravity-oauth-token`, `settings.json`
//!   (`storage.rs` resolves all three below the ACP directory, and `profile.rs` writes
//!   `settings.json` per instance).
//! * shared — `brain/` and `conversations/`
//!   (`builtin-assets/adapters/antigravity/src/hosts/t3code/acp-locator.mjs` locates a session at
//!   `<acpRoot>/brain/<id>` or `<acpRoot>/conversations/<id>.db`).
//!
//! A single symlink for the whole directory would write one instance's token into the native
//! home, so the directory is real and only its non-private children are projected.

use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
};

use agent_contracts::ProviderError;

/// Root-level native entries that must exist before the first projection.
///
/// Every one is established from code in this repository, not guessed:
/// * `skills` — the Skill mount target declared by `builtin-assets/targets/gemini.json`.
/// * `antigravity` / `antigravity-cli` / `antigravity-ide` — the client flavors enumerated by
///   `builtin-assets/adapters/antigravity/src/hosts/native/discovery.mjs` (`STANDARD_FLAVORS`)
///   and by `lib/paths.mjs` (`isDefaultNativeScope`).
/// * `brain` / `conversations` — the two session stores `lib/paths.mjs` and `discovery.mjs`
///   special-case by basename.
const KNOWN_SHARED_ROOT_ENTRIES: [&str; 6] = [
    "skills",
    "antigravity",
    "antigravity-cli",
    "antigravity-ide",
    "brain",
    "conversations",
];

/// Native entries inside `antigravity-acp` that must exist before the first projection.
const KNOWN_SHARED_ACP_ENTRIES: [&str; 2] = ["brain", "conversations"];

/// Root-level entries owned privately by an overlay and never linked from the native home.
///
/// `oauth_creds.json` and `google_accounts.json` are the two Google OAuth files
/// `profile.rs::has_saved_sign_in` reads directly out of `GEMINI_HOME`; the remaining entries
/// are standalone CLI tokens and backups that must never leak across accounts via symlinks.
const PRIVATE_ROOT_ENTRY_NAMES: [&str; 6] = [
    "oauth_creds.json",
    "google_accounts.json",
    "jetski-standalone-oauth-token",
    "antigravity-unified-session",
    "oauth_creds.json.bak",
    "google_accounts.json.bak",
];

/// Newly privatized root entries whose legacy symlinks back into `native_home` are safely
/// removed during materialization so existing overlays self-heal on upgrade.
const HEALABLE_LEGACY_PRIVATE_SYMLINKS: [&str; 4] = [
    "jetski-standalone-oauth-token",
    "antigravity-unified-session",
    "oauth_creds.json.bak",
    "google_accounts.json.bak",
];

/// `antigravity-acp` entries owned privately by an overlay.
///
/// Alongside the credential/settings files, `agy` refuses symlinked `daemon/` paths and
/// writes per-process runtime state under `log/`, `cache/`, and `crashes/`.
const PRIVATE_ACP_ENTRY_NAMES: [&str; 7] = [
    "acp_token.json",
    "antigravity-oauth-token",
    "settings.json",
    "daemon",
    "log",
    "cache",
    "crashes",
];

/// Newly privatized `antigravity-acp` runtime directories whose legacy symlinks back into
/// `native_home/antigravity-acp` are safely removed during materialization so existing overlays
/// self-heal on upgrade.
const HEALABLE_LEGACY_PRIVATE_ACP_SYMLINKS: [&str; 4] = ["daemon", "log", "cache", "crashes"];

/// Entries that stay local to the overlay instead of being projected.
const OVERLAY_LOCAL_ENTRY_NAMES: [&str; 1] = [".DS_Store"];

/// Layout or materialization failure.
#[derive(Debug)]
pub enum AntigravityOverlayError {
    PathConflict {
        native: PathBuf,
        overlay: PathBuf,
    },
    EntryConflict {
        entry: String,
        link: PathBuf,
        target: PathBuf,
    },
    PrivateEntrySymlink {
        entry: String,
        path: PathBuf,
    },
    ManagedDirectoryNotPrivate {
        path: PathBuf,
    },
    Io {
        path: PathBuf,
        source: io::Error,
    },
}

impl std::fmt::Display for AntigravityOverlayError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PathConflict { native, overlay } => write!(
                f,
                "Antigravity overlay '{}' must be different from the native GEMINI_HOME '{}'",
                overlay.display(),
                native.display()
            ),
            Self::EntryConflict {
                entry,
                link,
                target,
            } => write!(
                f,
                "Antigravity overlay entry '{entry}' at '{}' already exists and is not a symlink. \
                 The overlay looks like a copied ~/.gemini; delete its contents (except the \
                 instance's own credential files) and retry so sessions stay in the native \
                 directory. Intended target: '{}'.",
                link.display(),
                target.display()
            ),
            Self::PrivateEntrySymlink { entry, path } => write!(
                f,
                "Antigravity overlay credential '{entry}' at '{}' must be a real file, not a \
                 symlink. Unlink it and sign in again inside the overlay.",
                path.display()
            ),
            Self::ManagedDirectoryNotPrivate { path } => write!(
                f,
                "Antigravity managed overlay directory '{}' is not a real directory. It was \
                 replaced by a link or a file; delete it and retry so credentials stay inside \
                 this instance's own tree.",
                path.display()
            ),
            Self::Io { path, source } => write!(
                f,
                "Antigravity overlay filesystem operation failed for '{}': {source}",
                path.display()
            ),
        }
    }
}

impl std::error::Error for AntigravityOverlayError {}

impl From<AntigravityOverlayError> for ProviderError {
    fn from(error: AntigravityOverlayError) -> Self {
        match error {
            AntigravityOverlayError::Io { .. } => ProviderError::RuntimeUnavailable {
                message: error.to_string(),
            },
            _ => ProviderError::Validation {
                message: error.to_string(),
            },
        }
    }
}

fn io_error(path: &Path, source: io::Error) -> AntigravityOverlayError {
    AntigravityOverlayError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// Creates a directory that is **not** app-owned; never chmod-ed.
pub(super) fn create_plain_dir(path: &Path) -> Result<(), AntigravityOverlayError> {
    fs::create_dir_all(path).map_err(|error| io_error(path, error))
}

/// Creates an app-owned managed directory at `0700`.
///
/// Never applied to the native home: chmod-ing the vendor's own directory would mutate the
/// user's install. A managed directory a previous process replaced with a link is refused rather
/// than followed, because following it would make every later `0600` credential write land
/// inside someone else's tree.
pub(super) fn create_private_dir(path: &Path) -> Result<(), AntigravityOverlayError> {
    create_plain_dir(path)?;
    let metadata = fs::symlink_metadata(path).map_err(|error| io_error(path, error))?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(AntigravityOverlayError::ManagedDirectoryNotPrivate {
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

fn read_link_state(link: &Path) -> Result<LinkState, AntigravityOverlayError> {
    match fs::symlink_metadata(link) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(LinkState::Missing),
        Err(error) => Err(io_error(link, error)),
        Ok(metadata) if !metadata.file_type().is_symlink() => Ok(LinkState::NotSymlink),
        Ok(_) => fs::read_link(link)
            .map(LinkState::Symlink)
            .map_err(|error| io_error(link, error)),
    }
}

fn remove_path(path: &Path) -> Result<(), AntigravityOverlayError> {
    let metadata = fs::symlink_metadata(path).map_err(|error| io_error(path, error))?;
    if metadata.is_dir() && !metadata.file_type().is_symlink() {
        fs::remove_dir_all(path).map_err(|error| io_error(path, error))
    } else {
        fs::remove_file(path).map_err(|error| io_error(path, error))
    }
}

/// Links `target` at `link`, refusing to silently take over a real directory or file.
///
/// A non-symlink entry means the overlay is a copied `~/.gemini`, which would fork the session
/// history; that is a structured conflict, never a silent repair. There is no re-link exemption:
/// this crate has no evidence of an Antigravity runtime lock that a child may legitimately
/// create inside the overlay before the projection runs.
fn ensure_symlink(entry: &str, target: &Path, link: &Path) -> Result<(), AntigravityOverlayError> {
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
        LinkState::NotSymlink => Err(AntigravityOverlayError::EntryConflict {
            entry: entry.to_string(),
            link: link.to_path_buf(),
            target: target.to_path_buf(),
        }),
    }
}

/// Every native entry under `native` that is neither private nor overlay-local.
fn projected_entries(
    native: &Path,
    seed: &[&str],
    private: &[&str],
) -> Result<BTreeSet<String>, AntigravityOverlayError> {
    let mut entries: BTreeSet<String> = seed.iter().map(|name| name.to_string()).collect();
    for entry in fs::read_dir(native).map_err(|error| io_error(native, error))? {
        let entry = entry.map_err(|error| io_error(native, error))?;
        let name = entry.file_name().to_string_lossy().to_string();
        if !private.contains(&name.as_str()) && !OVERLAY_LOCAL_ENTRY_NAMES.contains(&name.as_str())
        {
            entries.insert(name);
        }
    }
    Ok(entries)
}

/// Projects every shared entry of one native directory into one overlay directory.
fn project_directory(
    native: &Path,
    overlay: &Path,
    seed: &[&str],
    private: &[&str],
) -> Result<(), AntigravityOverlayError> {
    for name in seed {
        create_plain_dir(&native.join(name))?;
    }
    for entry in projected_entries(native, seed, private)? {
        if private.contains(&entry.as_str()) {
            continue;
        }
        ensure_symlink(&entry, &native.join(&entry), &overlay.join(&entry))?;
    }
    Ok(())
}

fn reject_private_symlinks(
    overlay: &Path,
    private: &[&str],
) -> Result<(), AntigravityOverlayError> {
    for entry in private {
        let path = overlay.join(entry);
        if matches!(read_link_state(&path)?, LinkState::Symlink(_)) {
            return Err(AntigravityOverlayError::PrivateEntrySymlink {
                entry: entry.to_string(),
                path,
            });
        }
    }
    Ok(())
}

/// Builds the overlay for a managed Antigravity profile and validates credential isolation.
///
/// The native home must differ from the overlay. `antigravity-acp` is created as a real `0700`
/// directory because it holds the instance's own tokens, and only its shared children are
/// projected.
pub fn materialize_antigravity_overlay(
    native_home: &Path,
    overlay: &Path,
) -> Result<(), AntigravityOverlayError> {
    if overlay == native_home {
        return Err(AntigravityOverlayError::PathConflict {
            native: native_home.to_path_buf(),
            overlay: overlay.to_path_buf(),
        });
    }

    create_plain_dir(native_home)?;
    create_private_dir(overlay)?;

    // `antigravity-acp` is excluded from the root projection and handled one level down.
    const ACP_DIR: &str = "antigravity-acp";
    let root_seed: Vec<&str> = KNOWN_SHARED_ROOT_ENTRIES.to_vec();
    for name in &root_seed {
        create_plain_dir(&native_home.join(name))?;
    }
    let root_entries = projected_entries(native_home, &root_seed, &PRIVATE_ROOT_ENTRY_NAMES)?;
    for entry in root_entries {
        if entry == ACP_DIR || PRIVATE_ROOT_ENTRY_NAMES.contains(&entry.as_str()) {
            continue;
        }
        ensure_symlink(&entry, &native_home.join(&entry), &overlay.join(&entry))?;
    }

    let native_acp = native_home.join(ACP_DIR);
    let overlay_acp = overlay.join(ACP_DIR);
    create_plain_dir(&native_acp)?;
    create_private_dir(&overlay_acp)?;
    project_directory(
        &native_acp,
        &overlay_acp,
        &KNOWN_SHARED_ACP_ENTRIES,
        &PRIVATE_ACP_ENTRY_NAMES,
    )?;

    // Self-heal legacy symlinks pointing into `native_home` for the newly privatized root files.
    for entry in HEALABLE_LEGACY_PRIVATE_SYMLINKS {
        let link = overlay.join(entry);
        if let LinkState::Symlink(existing) = read_link_state(&link)? {
            let resolved = if existing.is_absolute() {
                existing
            } else {
                overlay.join(existing)
            };
            if resolved == native_home.join(entry) {
                remove_path(&link)?;
            }
        }
    }

    // Self-heal legacy symlinks pointing into `native_acp` for the newly privatized runtime dirs.
    for entry in HEALABLE_LEGACY_PRIVATE_ACP_SYMLINKS {
        let link = overlay_acp.join(entry);
        if let LinkState::Symlink(existing) = read_link_state(&link)? {
            let resolved = if existing.is_absolute() {
                existing
            } else {
                overlay_acp.join(existing)
            };
            if resolved == native_acp.join(entry) {
                remove_path(&link)?;
            }
        }
    }

    reject_private_symlinks(overlay, &PRIVATE_ROOT_ENTRY_NAMES)?;
    reject_private_symlinks(&overlay_acp, &PRIVATE_ACP_ENTRY_NAMES)?;
    Ok(())
}

#[cfg(test)]
#[path = "overlay_tests.rs"]
mod tests;
