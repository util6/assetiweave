//! Codex home layout resolution and Shadow Home materialization.
//!
//! A shared `CODEX_HOME` keeps sessions, skills and configuration in one place, while each
//! account instance owns an independent Shadow Home that only isolates `auth.json`. Everything
//! else is projected from the shared home through single-level symlinks.

use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
};

use agent_contracts::ProviderInstanceConfig;
use thiserror::Error;

/// Directory entries every Codex home is expected to contain.
const KNOWN_SHARED_DIRECTORIES: [&str; 11] = [
    "sessions",
    "archived_sessions",
    "sqlite",
    "shell_snapshots",
    "worktrees",
    "skills",
    "plugins",
    "cache",
    "logs",
    "mcp-oauth-locks",
    "thread-writer-locks",
];

/// Entries owned privately by a Shadow Home and never linked from the shared home.
const PRIVATE_ENTRY_NAMES: [&str; 3] = ["auth.json", "auth.lock", "models_cache.json"];

/// Entries that stay local to the Shadow Home instead of being projected.
const SHADOW_LOCAL_ENTRY_NAMES: [&str; 4] = ["log", "memories", "tmp", ".DS_Store"];

/// Entries an instance may deliberately **own** inside its Shadow Home.
///
/// A Coding Plan / compatible-gateway instance writes its own `config.toml` so it can declare a
/// dedicated `model_providers` entry without ever touching the user's `~/.codex/config.toml`.
/// When the Shadow Home already holds a real `config.toml`, the projection must leave it alone:
/// replacing it with a symlink would silently drop the gateway declaration, and treating it as
/// a copied home would refuse a layout this crate itself asked for. A *missing* `config.toml`
/// is still projected exactly as before.
const INSTANCE_OWNED_ENTRY_NAMES: [&str; 1] = ["config.toml"];

/// Runtime locks a Shadow Home may create first; they guard shared state and are re-linked.
const REPLACEABLE_SHARED_RUNTIME_ENTRIES: [&str; 3] = [
    "mcp-oauth-locks",
    "thread-writer-locks",
    ".sqlite-maintenance.lock",
];

const BUNDLED_MARKETPLACE: &str = "openai-bundled";

/// How an instance reaches its Codex home.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CodexHomeMode {
    /// `CODEX_HOME` points directly at one directory (fully isolated account).
    Direct,
    /// A shared `CODEX_HOME` plus a Shadow Home that only isolates credentials.
    AuthOverlay,
}

/// Resolved directory layout for one Codex account instance.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CodexHomeLayout {
    pub mode: CodexHomeMode,
    /// The shared CODEX_HOME that owns sessions and configuration.
    pub shared_home: PathBuf,
    /// The Shadow Home used as `CODEX_HOME` (only in [`CodexHomeMode::AuthOverlay`]).
    pub effective_home: Option<PathBuf>,
    /// Identity shared by instances that can switch accounts in place.
    pub continuation_key: String,
}

impl CodexHomeLayout {
    /// Directory handed to the Codex process as `CODEX_HOME`.
    pub fn process_home(&self) -> &Path {
        self.effective_home.as_deref().unwrap_or(&self.shared_home)
    }

    /// True when two instances can switch accounts inside one live thread.
    pub fn is_in_place_compatible_with(&self, other: &Self) -> bool {
        self.continuation_key == other.continuation_key && self.mode == other.mode
    }
}

/// Layout resolution or materialization failure.
#[derive(Debug, Error)]
pub enum CodexHomeError {
    #[error(
        "Codex shadow home '{shadow}' must be different from the shared CODEX_HOME '{shared}'"
    )]
    PathConflict { shared: PathBuf, shadow: PathBuf },
    #[error(
        "Codex shadow entry '{entry}' at '{link}' already exists and is not a symlink. \
         The shadow home looks like a copied CODEX_HOME; delete its contents (except auth.json) \
         and retry so sessions stay shared."
    )]
    EntryConflict {
        entry: String,
        link: PathBuf,
        target: PathBuf,
    },
    #[error(
        "Codex shadow credential '{entry}' at '{path}' must be a real file, not a symlink. \
         Unlink it and run `codex login` inside the shadow home."
    )]
    PrivateEntrySymlink { entry: String, path: PathBuf },
    #[error("Codex home filesystem operation failed for '{path}': {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error(
        "Codex managed directory '{path}' is not a real directory. It was replaced by a link or \
         a file; delete it and retry so credentials stay inside this instance's own tree."
    )]
    ManagedDirectoryNotPrivate { path: PathBuf },
}

fn io_error(path: &Path, source: io::Error) -> CodexHomeError {
    CodexHomeError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// Expands ADR-0020 portable anchors without performing canonicalization.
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
            let rest = rest.trim_start_matches('/');
            return home.join(".assetiweave").join(segment).join(rest);
        }
    }
    PathBuf::from(trimmed)
}

/// Resolves the shared home and optional Shadow Home for `config`.
///
/// * `shared_home_dir` + `isolated_dir` -> shared home plus an auth overlay Shadow Home.
/// * `isolated_dir` alone -> a fully isolated direct `CODEX_HOME`.
/// * neither -> `~/.codex`.
pub fn resolve_codex_home_layout(
    config: &ProviderInstanceConfig,
    host_home: &Path,
) -> CodexHomeLayout {
    let shared = config
        .shared_home_dir
        .as_ref()
        .map(|path| expand_portable_path(path.as_str(), host_home))
        .unwrap_or_else(|| host_home.join(".codex"));

    match (&config.shared_home_dir, &config.isolated_dir) {
        (Some(_), Some(isolated)) => {
            let shadow = expand_portable_path(isolated.as_str(), host_home);
            CodexHomeLayout {
                mode: CodexHomeMode::AuthOverlay,
                continuation_key: format!("codex:home:{}", shared.display()),
                shared_home: shared,
                effective_home: Some(shadow),
            }
        }
        (None, Some(isolated)) => {
            let direct = expand_portable_path(isolated.as_str(), host_home);
            CodexHomeLayout {
                mode: CodexHomeMode::Direct,
                continuation_key: format!("codex:home:{}", direct.display()),
                shared_home: direct,
                effective_home: None,
            }
        }
        _ => CodexHomeLayout {
            mode: CodexHomeMode::Direct,
            continuation_key: format!("codex:home:{}", shared.display()),
            shared_home: shared,
            effective_home: None,
        },
    }
}

fn create_dir(path: &Path) -> Result<(), CodexHomeError> {
    fs::create_dir_all(path).map_err(|error| io_error(path, error))
}

/// Creates an app-owned managed directory at `0700`.
///
/// Only ever applied to the Shadow Home, never to the shared `CODEX_HOME`: chmod-ing the
/// vendor's own directory would mutate the user's install. A managed directory that a previous
/// process replaced with a link is refused rather than followed, because following it would
/// make every later `0600` credential write land inside someone else's tree.
fn create_private_dir(path: &Path) -> Result<(), CodexHomeError> {
    create_dir(path)?;
    let metadata = fs::symlink_metadata(path).map_err(|error| io_error(path, error))?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(CodexHomeError::ManagedDirectoryNotPrivate {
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

fn read_link_state(link: &Path) -> Result<LinkState, CodexHomeError> {
    match fs::symlink_metadata(link) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(LinkState::Missing),
        Err(error) => Err(io_error(link, error)),
        Ok(metadata) if !metadata.file_type().is_symlink() => Ok(LinkState::NotSymlink),
        Ok(_) => fs::read_link(link)
            .map(LinkState::Symlink)
            .map_err(|error| io_error(link, error)),
    }
}

fn remove_path(path: &Path) -> Result<(), CodexHomeError> {
    let metadata = fs::symlink_metadata(path).map_err(|error| io_error(path, error))?;
    if metadata.is_dir() && !metadata.file_type().is_symlink() {
        fs::remove_dir_all(path).map_err(|error| io_error(path, error))
    } else {
        fs::remove_file(path).map_err(|error| io_error(path, error))
    }
}

fn ensure_symlink(entry: &str, target: &Path, link: &Path) -> Result<(), CodexHomeError> {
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
        LinkState::NotSymlink => {
            if !REPLACEABLE_SHARED_RUNTIME_ENTRIES.contains(&entry) {
                return Err(CodexHomeError::EntryConflict {
                    entry: entry.to_string(),
                    link: link.to_path_buf(),
                    target: target.to_path_buf(),
                });
            }
            remove_path(link)?;
            create_symlink(target, link).map_err(|error| io_error(link, error))
        }
    }
}

/// Builds the Shadow Home directory layout and validates credential isolation.
///
/// Direct layouts only ensure the directory exists; overlay layouts project every shared entry
/// (except private credentials and shadow-local state) and reject a copied home.
pub fn materialize_codex_shadow_home(layout: &CodexHomeLayout) -> Result<(), CodexHomeError> {
    let Some(shadow) = layout.effective_home.as_deref() else {
        return create_dir(&layout.shared_home);
    };
    if shadow == layout.shared_home {
        return Err(CodexHomeError::PathConflict {
            shared: layout.shared_home.clone(),
            shadow: shadow.to_path_buf(),
        });
    }

    create_dir(&layout.shared_home)?;
    create_private_dir(shadow)?;
    for directory in KNOWN_SHARED_DIRECTORIES {
        create_dir(&layout.shared_home.join(directory))?;
    }

    let mut entries = BTreeSet::new();
    entries.extend(KNOWN_SHARED_DIRECTORIES.iter().map(|name| name.to_string()));
    for entry in
        fs::read_dir(&layout.shared_home).map_err(|error| io_error(&layout.shared_home, error))?
    {
        let entry = entry.map_err(|error| io_error(&layout.shared_home, error))?;
        let name = entry.file_name().to_string_lossy().to_string();
        if !PRIVATE_ENTRY_NAMES.contains(&name.as_str())
            && !SHADOW_LOCAL_ENTRY_NAMES.contains(&name.as_str())
        {
            entries.insert(name);
        }
    }

    for private in PRIVATE_ENTRY_NAMES {
        if private == "auth.json" {
            continue;
        }
        let private_path = shadow.join(private);
        if matches!(read_link_state(&private_path)?, LinkState::Symlink(_)) {
            remove_path(&private_path)?;
        }
    }

    for entry in entries {
        if PRIVATE_ENTRY_NAMES.contains(&entry.as_str()) {
            continue;
        }
        if INSTANCE_OWNED_ENTRY_NAMES.contains(&entry.as_str())
            && matches!(
                read_link_state(&shadow.join(&entry))?,
                LinkState::NotSymlink
            )
        {
            continue;
        }
        ensure_symlink(
            &entry,
            &layout.shared_home.join(&entry),
            &shadow.join(&entry),
        )?;
    }

    let auth_path = shadow.join("auth.json");
    if matches!(read_link_state(&auth_path)?, LinkState::Symlink(_)) {
        return Err(CodexHomeError::PrivateEntrySymlink {
            entry: "auth.json".to_string(),
            path: auth_path,
        });
    }
    Ok(())
}

/// Extra `-c` overrides required for a Shadow Home (bundled marketplace source).
pub fn codex_home_launch_args(layout: &CodexHomeLayout) -> Vec<String> {
    let Some(shadow) = layout.effective_home.as_deref() else {
        return Vec::new();
    };
    let source = shadow
        .join(".tmp")
        .join("bundled-marketplaces")
        .join(BUNDLED_MARKETPLACE);
    vec![
        "-c".to_string(),
        format!(
            "marketplaces.{BUNDLED_MARKETPLACE}.source={}",
            serde_json::to_string(&source.to_string_lossy()).unwrap_or_default()
        ),
    ]
}

#[cfg(test)]
#[path = "home_tests.rs"]
mod tests;
