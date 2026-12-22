//! OpenCode directory split: native configuration shared, managed data isolated.
//!
//! OpenCode keeps its OAuth sign-in inside a SQLite database under `XDG_DATA_HOME`. Two managed
//! accounts sharing one data root therefore overwrite each other's login state. But its
//! configuration — every mounted Skill and global setting — lives under `XDG_CONFIG_HOME`, and
//! isolating that would hide the user's own setup.
//!
//! The split is therefore deliberate: `XDG_CONFIG_HOME` stays on the **native** config root and
//! `XDG_DATA_HOME` moves to a managed per-instance directory. `HOME` is never rewritten.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use agent_contracts::ProviderInstanceConfig;

use crate::sandbox::{SandboxLayout, SandboxPlan};

/// Sandbox state every OpenCode instance is pinned to.
pub const OPENCODE_SANDBOX_LAYOUT: SandboxLayout = SandboxLayout::IsolatedData;

/// Resolved directory split for one OpenCode account instance.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OpenCodeDataLayout {
    /// The host's own configuration root, handed to the child as `XDG_CONFIG_HOME`.
    pub native_config_dir: PathBuf,
    /// The managed per-instance data root, handed to the child as `XDG_DATA_HOME`.
    pub managed_data_dir: PathBuf,
    /// Identity shared by instances that can switch accounts in place.
    pub continuation_key: String,
}

/// Expands ADR-0020 portable anchors against `home` without canonicalization.
///
/// Identical to the CodeBuddy / Codex / Claude driver-side contract.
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

/// The host's own XDG configuration root.
///
/// An explicit `XDG_CONFIG_HOME` on the host wins; otherwise `~/.config`.
// Explicit host env boundary: engine driver native config root (ADR-0029 T05).
#[allow(clippy::disallowed_methods)]
pub fn native_config_dir(host_home: &Path) -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| host_home.join(".config"))
}

/// Resolves the native-config / managed-data split for `config`.
///
/// `isolated_dir` overrides the managed data root; by default it is
/// `@local-data/provider-accounts/opencode/<instance_id>/data`, which is the anchor the control
/// plane writes as well.
pub fn resolve_opencode_data_layout(
    config: &ProviderInstanceConfig,
    host_home: &Path,
) -> OpenCodeDataLayout {
    let native_config_dir = native_config_dir(host_home);
    let managed_data_dir = config
        .isolated_dir
        .as_ref()
        .map(|path| expand_portable_path(path.as_str(), host_home))
        .unwrap_or_else(|| {
            host_home
                .join(".assetiweave")
                .join("local-data")
                .join("provider-accounts")
                .join("opencode")
                .join(config.instance_id.as_str())
                .join("data")
        });

    OpenCodeDataLayout {
        continuation_key: format!("opencode:config:{}", native_config_dir.display()),
        native_config_dir,
        managed_data_dir,
    }
}

/// Applies the split onto a child environment.
///
/// `HOME` is deliberately absent: the host's real home is what the CLI expects.
pub fn apply_opencode_environment(env: &mut BTreeMap<String, String>, layout: &OpenCodeDataLayout) {
    env.insert(
        "XDG_CONFIG_HOME".to_string(),
        layout.native_config_dir.to_string_lossy().into_owned(),
    );
    env.insert(
        "XDG_DATA_HOME".to_string(),
        layout.managed_data_dir.to_string_lossy().into_owned(),
    );
}

/// Creates the managed data root for one instance at `0700`.
///
/// This root holds OpenCode's OAuth database, so it is app-owned and private. A directory a
/// previous process replaced with a link is refused rather than followed: following it would
/// hand one instance's sign-in to another.
pub fn prepare_opencode_data(layout: &OpenCodeDataLayout) -> io::Result<()> {
    let path = &layout.managed_data_dir;
    std::fs::create_dir_all(path)?;
    let metadata = std::fs::symlink_metadata(path)?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "managed OpenCode data root {} is not a real directory",
                path.display()
            ),
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// True when a plan produced for OpenCode leaves `HOME` native.
pub fn plan_keeps_native_home(plan: &SandboxPlan) -> bool {
    !plan.environment().contains_key("HOME")
}

#[cfg(test)]
#[path = "home_tests.rs"]
mod tests;
