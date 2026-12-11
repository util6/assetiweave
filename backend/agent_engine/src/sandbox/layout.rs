//! Instance directory planning with a three-state sandbox contract.
//!
//! # The iron law
//!
//! Under [`SandboxLayout::NativePrimary`] and [`SandboxLayout::AuthOverlay`] the child process
//! must see the **host's own** `HOME` and `XDG_*` roots, untouched. Sessions therefore land
//! 100% back in the vendor's native directories (`~/.codex/sessions`, `~/.claude/projects`, …)
//! and a managed account differs from a native one only through the host-specific variable its
//! driver injects (`CODEX_HOME`, `CLAUDE_CONFIG_DIR`, `GEMINI_HOME`, `CODEBUDDY_CONFIG_DIR`).
//!
//! Rewriting `HOME`/`XDG_*` is how an "isolated" instance silently stops writing its history to
//! the place the user reads it from, so that rewrite no longer exists anywhere in this module.
//!
//! [`SandboxLayout::IsolatedData`] is the single deliberate exception: it keeps `HOME` native,
//! keeps `XDG_CONFIG_HOME` pointed at the **native** config directory (so every mounted Skill and
//! global setting stays shared) and redirects only `XDG_DATA_HOME` at a managed per-instance
//! directory. That is what stops two OAuth identities from overwriting each other inside one
//! SQLite store while still sharing configuration.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use agent_contracts::{ProviderInstanceId, StorageLayout};

/// Sandbox state chosen for one provider instance.
///
/// This is the engine-side three-state contract. It is deliberately **not** the persisted
/// `StorageLayout` wire enum: the control-plane column still stores the legacy two values, so
/// [`sandbox_layout_for`] maps them onto the three states without touching the database.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum SandboxLayout {
    /// Straight through to the host's own directories: zero intervention at all.
    NativePrimary,
    /// Host directories untouched; the driver injects only a host-specific override variable
    /// (for example `CODEX_HOME`) so credentials stay per-instance while sessions stay native.
    AuthOverlay,
    /// Host `HOME` and `XDG_CONFIG_HOME`; managed `XDG_DATA_HOME`.
    IsolatedData,
}

impl SandboxLayout {
    /// Wire token reported to the child process as `ASSETIWEAVE_STORAGE_LAYOUT`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NativePrimary => "native_primary",
            Self::AuthOverlay => "auth_overlay",
            Self::IsolatedData => "isolated_data",
        }
    }

    /// True when this layout may never rewrite `HOME` or any `XDG_*` root.
    pub const fn forbids_home_and_xdg_rewrite(self) -> bool {
        matches!(self, Self::NativePrimary | Self::AuthOverlay)
    }
}

/// Concrete directory layout prepared for one provider instance.
///
/// `home` and `config` are *descriptive* under every layout: they tell the driver where the
/// native directories are. They are not environment overrides — see [`SandboxPlan::environment`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SandboxPlan {
    layout: SandboxLayout,
    root: PathBuf,
    home: PathBuf,
    config: PathBuf,
    data: PathBuf,
    cache: PathBuf,
    tmp: PathBuf,
}

impl SandboxPlan {
    /// Plans a native-primary layout: the host home with managed scratch directories beside it.
    pub fn native_primary(
        app_data_root: &Path,
        instance_id: &ProviderInstanceId,
        host_home: Option<&Path>,
    ) -> Self {
        Self::host_rooted(
            app_data_root,
            instance_id,
            host_home,
            SandboxLayout::NativePrimary,
            None,
        )
    }

    /// Plans an auth-overlay layout: identical directories to [`Self::native_primary`], but the
    /// driver is expected to inject its own host-specific config variable.
    pub fn auth_overlay(
        app_data_root: &Path,
        instance_id: &ProviderInstanceId,
        host_home: Option<&Path>,
    ) -> Self {
        Self::host_rooted(
            app_data_root,
            instance_id,
            host_home,
            SandboxLayout::AuthOverlay,
            None,
        )
    }

    /// Plans an isolated-data layout: native `HOME` and native `XDG_CONFIG_HOME`, managed data.
    ///
    /// `native_config_dir` is the host's own configuration root (shared configuration and every
    /// mounted Skill); only [`SandboxPlan::data`] is managed.
    pub fn isolated_data(
        app_data_root: &Path,
        instance_id: &ProviderInstanceId,
        host_home: Option<&Path>,
        native_config_dir: Option<&Path>,
    ) -> Self {
        Self::host_rooted(
            app_data_root,
            instance_id,
            host_home,
            SandboxLayout::IsolatedData,
            native_config_dir,
        )
    }

    fn host_rooted(
        app_data_root: &Path,
        instance_id: &ProviderInstanceId,
        host_home: Option<&Path>,
        layout: SandboxLayout,
        native_config_dir: Option<&Path>,
    ) -> Self {
        let root = app_data_root.join("instances").join(instance_id.as_str());
        let home = host_home
            .map(Path::to_path_buf)
            .unwrap_or_else(|| root.join("home"));
        let config = native_config_dir
            .map(Path::to_path_buf)
            .unwrap_or_else(|| root.join("config"));
        Self {
            layout,
            home,
            config,
            data: root.join("data"),
            cache: root.join("cache"),
            tmp: root.join("tmp"),
            root,
        }
    }

    /// Returns the sandbox state that produced this plan.
    pub const fn layout(&self) -> SandboxLayout {
        self.layout
    }

    /// Returns the instance root directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Returns the host home directory this plan observes (never an env override).
    pub fn home(&self) -> &Path {
        &self.home
    }

    /// Returns the configuration directory this plan observes.
    ///
    /// Under [`SandboxLayout::IsolatedData`] this is the **native** config root.
    pub fn config(&self) -> &Path {
        &self.config
    }

    /// Returns the managed data directory.
    pub fn data(&self) -> &Path {
        &self.data
    }

    /// Returns the managed cache directory.
    pub fn cache(&self) -> &Path {
        &self.cache
    }

    /// Returns the managed temporary directory.
    pub fn tmp(&self) -> &Path {
        &self.tmp
    }

    /// Returns the environment variables this plan pins onto the child process.
    ///
    /// [`SandboxLayout::NativePrimary`] and [`SandboxLayout::AuthOverlay`] return an **empty**
    /// map: not a single `HOME` or `XDG_*` value is rewritten, so the child inherits the host's
    /// real roots. [`SandboxLayout::IsolatedData`] pins only `XDG_CONFIG_HOME` (native) and
    /// `XDG_DATA_HOME` (managed); `HOME` and `XDG_CACHE_HOME`/`TMPDIR` stay native.
    pub fn environment(&self) -> BTreeMap<String, String> {
        let mut env = BTreeMap::new();
        match self.layout {
            SandboxLayout::NativePrimary | SandboxLayout::AuthOverlay => {}
            SandboxLayout::IsolatedData => {
                env.insert("XDG_CONFIG_HOME".to_string(), display(&self.config));
                env.insert("XDG_DATA_HOME".to_string(), display(&self.data));
            }
        }
        env
    }

    /// Creates the **managed** directories in the plan.
    ///
    /// `home` and `config` are intentionally skipped: they may be the host's real directories,
    /// and a sandbox planner must never be the thing that creates `~/.config`.
    pub fn prepare(&self) -> io::Result<()> {
        for dir in [&self.root, &self.data, &self.cache, &self.tmp] {
            std::fs::create_dir_all(dir)?;
        }
        Ok(())
    }

    /// Returns true when `path` lives under the planned managed root.
    pub fn contains(&self, path: &Path) -> bool {
        path.starts_with(&self.root)
    }
}

/// Plans the directory layout for an explicit sandbox state.
pub fn plan_layout(
    app_data_root: &Path,
    instance_id: &ProviderInstanceId,
    layout: SandboxLayout,
    host_home: Option<&Path>,
    native_config_dir: Option<&Path>,
) -> SandboxPlan {
    match layout {
        SandboxLayout::NativePrimary => {
            SandboxPlan::native_primary(app_data_root, instance_id, host_home)
        }
        SandboxLayout::AuthOverlay => {
            SandboxPlan::auth_overlay(app_data_root, instance_id, host_home)
        }
        SandboxLayout::IsolatedData => {
            SandboxPlan::isolated_data(app_data_root, instance_id, host_home, native_config_dir)
        }
    }
}

/// Maps a persisted control-plane layout onto the engine's three-state contract.
///
/// The legacy `t3_isolated` wire value no longer means "pin HOME and every XDG root": that
/// behaviour is what made sessions land outside the vendor's own directories. It now resolves to
/// [`SandboxLayout::AuthOverlay`], the maintainer-decided default managed layout, in which the
/// host roots stay native and only the driver's own override variable separates accounts.
pub const fn sandbox_layout_for(storage_layout: StorageLayout) -> SandboxLayout {
    match storage_layout {
        StorageLayout::NativePrimary => SandboxLayout::NativePrimary,
        StorageLayout::T3Isolated => SandboxLayout::AuthOverlay,
    }
}

fn display(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[cfg(test)]
#[path = "layout_tests.rs"]
mod tests;
