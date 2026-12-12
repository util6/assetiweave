//! Per-instance `CLAUDE_CONFIG_DIR` resolution, AuthOverlay materialization and process
//! environment isolation.
//!
//! A managed Claude account is an **auth overlay**: its own credential file stays private inside
//! an app-owned directory, while every shared entry — the `projects/` session store, mounted
//! `skills/`, and anything else the user's native `~/.claude` holds — is projected through a
//! single-level direct symlink (ADR-0001) so the account reads the same history the user reads.
//! `HOME` and the `XDG_*` roots are never rewritten.
//!
//! # Why the shared set is a deny-list, not a fixed list
//!
//! The private set is small and provable from this crate's own code: `.credentials.json` is the
//! only file the driver treats as a credential (`claude_auth_hint`). Everything else in the
//! native home is projected. A fixed allow-list would silently *hide* any entry this build does
//! not know about, which is how a managed account ends up with an empty session history.
//! `KNOWN_SHARED_DIRECTORIES` is therefore only a seed that guarantees the two entries we have
//! hard evidence for exist in the native home before the first projection.

use std::{
    collections::{BTreeSet, HashMap},
    fs, io,
    path::{Path, PathBuf},
};

use agent_contracts::{ProviderInstanceConfig, StorageLayout};
use thiserror::Error;

use super::options::{compact_args, compact_env, compact_settings, ClaudeLaunchOptions};

/// Native-home entries that must exist before the first projection.
///
/// Both are established from code, not guessed:
/// * `projects` — the session store. `builtin-assets/adapters/claude-code/src/hosts/t3code/instances.mjs`
///   resolves a Claude config dir to `<dir>/projects`, and `asset_core`'s conversation repo
///   seeds the stream location as `~/.claude/projects`.
/// * `skills` — the Skill mount target declared by `builtin-assets/targets/claude.json`.
const KNOWN_SHARED_DIRECTORIES: [&str; 2] = ["projects", "skills"];

/// Entries owned privately by an overlay and never linked from the native home.
///
/// `.credentials.json` is the only file this driver reads as a credential
/// (see [`claude_auth_hint`]); linking it would hand one instance's sign-in to another.
const PRIVATE_ENTRY_NAMES: [&str; 1] = [".credentials.json"];

/// Entries that stay local to the overlay instead of being projected.
const OVERLAY_LOCAL_ENTRY_NAMES: [&str; 1] = [".DS_Store"];

/// How an instance reaches its Claude configuration directory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClaudeHomeMode {
    /// `CLAUDE_CONFIG_DIR` points directly at one directory (the machine's own native home).
    Direct,
    /// A native home plus an overlay that only isolates credentials.
    AuthOverlay,
}

/// Layout resolution or materialization failure.
#[derive(Debug, Error)]
pub enum ClaudeHomeError {
    #[error("Claude overlay '{overlay}' must be different from the native config dir '{native}'")]
    PathConflict { native: PathBuf, overlay: PathBuf },
    #[error(
        "Claude overlay entry '{entry}' at '{link}' already exists and is not a symlink. The \
         overlay looks like a copied ~/.claude; delete its contents (except .credentials.json) and \
         retry so sessions stay in the native directory."
    )]
    EntryConflict {
        entry: String,
        link: PathBuf,
        target: PathBuf,
    },
    #[error(
        "Claude overlay credential '{entry}' at '{path}' must be a real file, not a symlink. \
         Unlink it and run `claude login` inside the overlay."
    )]
    PrivateEntrySymlink { entry: String, path: PathBuf },
    #[error(
        "Claude managed overlay directory '{path}' is not a real directory. It was replaced by a \
         link or a file; delete it and retry so credentials stay inside this instance's own tree."
    )]
    ManagedDirectoryNotPrivate { path: PathBuf },
    #[error(
        "Claude instance '{instance_id}' cannot use the isolated-data layout: Claude Code keeps \
         its sessions under CLAUDE_CONFIG_DIR, which this driver overlays directly."
    )]
    IsolatedDataUnsupported { instance_id: String },
    #[error("Claude home filesystem operation failed for '{path}': {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

fn io_error(path: &Path, source: io::Error) -> ClaudeHomeError {
    ClaudeHomeError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// Environment variables a host Claude Code session exports into its children.
const CLAUDE_HOST_SESSION_VARIABLES: [&str; 12] = [
    "CLAUDECODE",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_HOST_SESSION_ID",
    "CLAUDE_CODE_CHILD_SESSION",
    "CLAUDE_CODE_SESSION_ATTENDED",
    "CLAUDE_CODE_MESSAGING_SOCKET",
    "CLAUDE_CODE_MESSAGING_TOKEN",
    "CLAUDE_CODE_EXECPATH",
    "CLAUDE_CODE_DESKTOP_APP_VERSION",
    "CLAUDE_EFFORT",
    "CLAUDE_PID",
    "CLAUDE_AGENT_SDK_VERSION",
];

/// Anthropic variables that must never leak between account instances.
///
/// System proxy variables are deliberately absent: the host proxy is a legitimate part of
/// the environment and a provider CLI that cannot reach the network is worse than a shared
/// proxy setting.
const LEAKED_ENVIRONMENT_VARIABLES: [&str; 11] = [
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "ANTHROPIC_MODEL",
    "ANTHROPIC_SMALL_FAST_MODEL",
    "ANTHROPIC_DEFAULT_HAIKU_MODEL",
    "ANTHROPIC_DEFAULT_SONNET_MODEL",
    "ANTHROPIC_DEFAULT_OPUS_MODEL",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "ELECTRON_RUN_AS_NODE",
];

const OPENROUTER_BASE_URL: &str = "https://openrouter.ai/api";

/// Connection preset for an instance.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClaudeRoutePreset {
    /// Anthropic subscription or API key using the CLI's native configuration.
    Direct,
    /// OpenRouter's Anthropic-compatible endpoint.
    OpenRouter,
    /// Any custom Anthropic-compatible endpoint supplied through env overrides.
    Local,
}

impl ClaudeRoutePreset {
    /// Reads `driver_config.route` from the instance.
    pub fn from_config(config: &ProviderInstanceConfig) -> Self {
        let route = config
            .driver_config
            .as_ref()
            .and_then(|value| value.get("route"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or("direct");
        match route {
            "openrouter" => Self::OpenRouter,
            "local" => Self::Local,
            _ => Self::Direct,
        }
    }
}

/// Resolved Claude configuration directory.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClaudeHomeLayout {
    pub mode: ClaudeHomeMode,
    /// The native `~/.claude` (or an explicit `shared_home_dir`) that owns sessions and config.
    pub native_home: PathBuf,
    /// The overlay handed to the child as `CLAUDE_CONFIG_DIR` (only in
    /// [`ClaudeHomeMode::AuthOverlay`]).
    pub overlay_dir: Option<PathBuf>,
    /// Identity shared by instances that can switch accounts in place.
    ///
    /// Keyed on the **native** home, so every managed instance of one engine that shares a
    /// native home also shares a continuation key.
    pub continuation_key: String,
    pub route: ClaudeRoutePreset,
}

impl ClaudeHomeLayout {
    /// Directory handed to the Claude process as `CLAUDE_CONFIG_DIR`.
    pub fn process_home(&self) -> &Path {
        self.overlay_dir.as_deref().unwrap_or(&self.native_home)
    }

    /// True when two instances share one native Claude session store.
    pub fn is_in_place_compatible_with(&self, other: &Self) -> bool {
        self.continuation_key == other.continuation_key && self.mode == other.mode
    }
}

/// Expands ADR-0020 portable anchors without canonicalization.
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

/// Resolves the native home and, for a managed account, the overlay directory.
///
/// * `shared_home_dir` (or its absence) decides the native home, defaulting to `~/.claude`.
/// * `isolated_dir` decides the overlay, defaulting to
///   `@local-data/provider-accounts/claude/<instance_id>`.
/// * [`StorageLayout::NativePrimary`] never gets an overlay: it *is* the machine's own slot.
/// * [`StorageLayout::IsolatedData`] is not a Claude layout and is rejected.
pub fn resolve_claude_home(
    config: &ProviderInstanceConfig,
    host_home: &Path,
) -> Result<ClaudeHomeLayout, ClaudeHomeError> {
    let native_home = config
        .shared_home_dir
        .as_ref()
        .map(|path| expand_portable_path(path.as_str(), host_home))
        .unwrap_or_else(|| host_home.join(".claude"));

    let mode = match config.storage_layout {
        StorageLayout::NativePrimary => ClaudeHomeMode::Direct,
        StorageLayout::AuthOverlay => ClaudeHomeMode::AuthOverlay,
        StorageLayout::IsolatedData => {
            return Err(ClaudeHomeError::IsolatedDataUnsupported {
                instance_id: config.instance_id.to_string(),
            })
        }
    };

    let overlay_dir = match mode {
        ClaudeHomeMode::Direct => None,
        ClaudeHomeMode::AuthOverlay => Some(
            config
                .isolated_dir
                .as_ref()
                .map(|path| expand_portable_path(path.as_str(), host_home))
                .unwrap_or_else(|| {
                    host_home
                        .join(".assetiweave")
                        .join("local-data")
                        .join("provider-accounts")
                        .join("claude")
                        .join(config.instance_id.as_str())
                }),
        ),
    };

    let canonical = fs::canonicalize(&native_home).unwrap_or_else(|_| native_home.clone());
    Ok(ClaudeHomeLayout {
        mode,
        continuation_key: format!("claude:home:{}", canonical.display()),
        native_home,
        overlay_dir,
        route: ClaudeRoutePreset::from_config(config),
    })
}

fn create_dir(path: &Path) -> Result<(), ClaudeHomeError> {
    fs::create_dir_all(path).map_err(|error| io_error(path, error))
}

/// Creates the app-owned overlay directory at `0700`.
///
/// Never applied to the native home: chmod-ing the vendor's own directory would mutate the
/// user's install. An overlay a previous process replaced with a link is refused rather than
/// followed, because following it would make every later `0600` credential write land inside
/// someone else's tree.
fn create_private_dir(path: &Path) -> Result<(), ClaudeHomeError> {
    create_dir(path)?;
    let metadata = fs::symlink_metadata(path).map_err(|error| io_error(path, error))?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(ClaudeHomeError::ManagedDirectoryNotPrivate {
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

fn read_link_state(link: &Path) -> Result<LinkState, ClaudeHomeError> {
    match fs::symlink_metadata(link) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(LinkState::Missing),
        Err(error) => Err(io_error(link, error)),
        Ok(metadata) if !metadata.file_type().is_symlink() => Ok(LinkState::NotSymlink),
        Ok(_) => fs::read_link(link)
            .map(LinkState::Symlink)
            .map_err(|error| io_error(link, error)),
    }
}

fn remove_path(path: &Path) -> Result<(), ClaudeHomeError> {
    let metadata = fs::symlink_metadata(path).map_err(|error| io_error(path, error))?;
    if metadata.is_dir() && !metadata.file_type().is_symlink() {
        fs::remove_dir_all(path).map_err(|error| io_error(path, error))
    } else {
        fs::remove_file(path).map_err(|error| io_error(path, error))
    }
}

/// Links `target` at `link`, refusing to silently take over a real directory or file.
///
/// A non-symlink entry means the overlay is a copied `~/.claude`, which would fork the session
/// history; that is a structured conflict, never a silent repair. Unlike Codex there is **no**
/// re-link exemption: this crate has no evidence of a Claude runtime lock that a child may
/// legitimately create inside the overlay before the projection runs.
fn ensure_symlink(entry: &str, target: &Path, link: &Path) -> Result<(), ClaudeHomeError> {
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
        LinkState::NotSymlink => Err(ClaudeHomeError::EntryConflict {
            entry: entry.to_string(),
            link: link.to_path_buf(),
            target: target.to_path_buf(),
        }),
    }
}

/// Builds the overlay directory layout and validates credential isolation.
///
/// A direct layout only ensures the native home exists; an overlay layout projects every native
/// entry (except the private credential and overlay-local state) and rejects a copied home.
pub fn materialize_claude_overlay(layout: &ClaudeHomeLayout) -> Result<(), ClaudeHomeError> {
    let Some(overlay) = layout.overlay_dir.as_deref() else {
        return create_dir(&layout.native_home);
    };
    if overlay == layout.native_home {
        return Err(ClaudeHomeError::PathConflict {
            native: layout.native_home.clone(),
            overlay: overlay.to_path_buf(),
        });
    }

    create_dir(&layout.native_home)?;
    create_private_dir(overlay)?;
    for directory in KNOWN_SHARED_DIRECTORIES {
        create_dir(&layout.native_home.join(directory))?;
    }

    let mut entries = BTreeSet::new();
    entries.extend(KNOWN_SHARED_DIRECTORIES.iter().map(|name| name.to_string()));
    for entry in
        fs::read_dir(&layout.native_home).map_err(|error| io_error(&layout.native_home, error))?
    {
        let entry = entry.map_err(|error| io_error(&layout.native_home, error))?;
        let name = entry.file_name().to_string_lossy().to_string();
        if !PRIVATE_ENTRY_NAMES.contains(&name.as_str())
            && !OVERLAY_LOCAL_ENTRY_NAMES.contains(&name.as_str())
        {
            entries.insert(name);
        }
    }

    for entry in entries {
        if PRIVATE_ENTRY_NAMES.contains(&entry.as_str()) {
            continue;
        }
        ensure_symlink(
            &entry,
            &layout.native_home.join(&entry),
            &overlay.join(&entry),
        )?;
    }

    for private in PRIVATE_ENTRY_NAMES {
        let path = overlay.join(private);
        if matches!(read_link_state(&path)?, LinkState::Symlink(_)) {
            return Err(ClaudeHomeError::PrivateEntrySymlink {
                entry: private.to_string(),
                path,
            });
        }
    }
    Ok(())
}

/// Builds the fully isolated child environment.
pub fn claude_environment(
    config: &ProviderInstanceConfig,
    layout: &ClaudeHomeLayout,
    host_environment: &HashMap<String, String>,
) -> HashMap<String, String> {
    let mut env: HashMap<String, String> = host_environment
        .iter()
        .filter(|(name, _)| {
            crate::sandbox::environment::is_safe_inherited(name)
                && !CLAUDE_HOST_SESSION_VARIABLES.contains(&name.as_str())
                && !LEAKED_ENVIRONMENT_VARIABLES.contains(&name.as_str())
        })
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();

    for var in &config.env_overrides {
        // Sensitive rows arrive with an empty value unless the service already decrypted
        // them; never hand an empty string to the child process for a declared name.
        if var.sensitive && var.value.is_empty() {
            continue;
        }
        if !var.name.trim().is_empty() {
            env.insert(var.name.clone(), var.value.clone());
        }
    }

    for (name, value) in compact_env(&compact_settings(config)) {
        env.insert(name, value);
    }

    if layout.route == ClaudeRoutePreset::OpenRouter && !env.contains_key("ANTHROPIC_BASE_URL") {
        env.insert(
            "ANTHROPIC_BASE_URL".to_string(),
            OPENROUTER_BASE_URL.to_string(),
        );
    }
    env.insert(
        "CLAUDE_CONFIG_DIR".to_string(),
        layout.process_home().to_string_lossy().to_string(),
    );
    env.insert(
        "CLAUDE_CODE_ENTRYPOINT".to_string(),
        "assetiweave".to_string(),
    );
    env
}

/// How an instance authenticates, inferred from its environment and config directory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClaudeAuthHint {
    ApiKey,
    CredentialFile,
    Unknown,
}

/// Detects obvious authentication sources without starting a Claude session.
pub fn claude_auth_hint(
    config: &ProviderInstanceConfig,
    layout: &ClaudeHomeLayout,
    env: &HashMap<String, String>,
) -> ClaudeAuthHint {
    let has_env_key = ["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN"]
        .iter()
        .any(|name| env.get(*name).is_some_and(|value| !value.trim().is_empty()));
    if has_env_key || config.auth_method.as_deref() == Some("api_key") {
        return ClaudeAuthHint::ApiKey;
    }
    if layout.process_home().join(".credentials.json").is_file() {
        return ClaudeAuthHint::CredentialFile;
    }
    ClaudeAuthHint::Unknown
}

/// Launch arguments derived from instance configuration and interaction mode.
pub fn claude_launch_args(options: ClaudeLaunchOptions<'_>) -> Vec<String> {
    let ClaudeLaunchOptions {
        config,
        model,
        resume_session,
        plan_mode,
        permission_mode,
        ephemeral,
    } = options;
    let mut args = vec![
        "-p".to_string(),
        "--input-format".to_string(),
        "stream-json".to_string(),
        "--output-format".to_string(),
        "stream-json".to_string(),
        "--verbose".to_string(),
        "--include-partial-messages".to_string(),
        "--permission-prompt-tool".to_string(),
        "stdio".to_string(),
    ];
    let native_permission = if plan_mode {
        "plan"
    } else {
        match permission_mode {
            agent_contracts::PermissionMode::Supervised => "default",
            agent_contracts::PermissionMode::AutoAcceptEdits
            | agent_contracts::PermissionMode::Auto => "acceptEdits",
            agent_contracts::PermissionMode::FullAccess => "bypassPermissions",
        }
    };
    args.push("--permission-mode".to_string());
    args.push(native_permission.to_string());
    if plan_mode {
        args.push("--append-system-prompt".to_string());
        args.push("Do not edit files while planning.".to_string());
    }
    // Compact settings contribute `--autocompact <tokens>` (real CLI flag).
    args.extend(compact_args(&compact_settings(config)));
    if let Some(model) = model.filter(|model| !model.trim().is_empty()) {
        if !agent_contracts::is_default_model_sentinel(model) {
            args.push("--model".to_string());
            args.push(model.to_string());
        }
    }
    if let Some(session) = resume_session.filter(|session| !session.trim().is_empty()) {
        args.push("--resume".to_string());
        args.push(session.to_string());
    }
    if ephemeral {
        // `claude --no-session-persistence` (Claude Code 2.1.x) keeps the turn off disk.
        args.push("--no-session-persistence".to_string());
    }
    args.extend(config.launch_args.iter().cloned());
    args
}

#[cfg(test)]
#[path = "home_tests.rs"]
mod tests;
