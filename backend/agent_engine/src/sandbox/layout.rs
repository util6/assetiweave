//! Instance-isolated directory planning.
//!
//! Multi-account safety starts with separate home/config/cache/temp roots. The default
//! [`StorageLayout::T3Isolated`] gives each [`ProviderInstanceId`] its own directory tree so two
//! accounts of the same provider never read or write each other's credentials.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use agent_contracts::{ProviderInstanceId, StorageLayout};

/// Concrete directory layout prepared for one provider instance.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SandboxPlan {
    layout: StorageLayout,
    root: PathBuf,
    home: PathBuf,
    config: PathBuf,
    data: PathBuf,
    cache: PathBuf,
    tmp: PathBuf,
}

impl SandboxPlan {
    /// Plans a T3-isolated directory tree under `<app_data_root>/instances/<instance>`.
    pub fn t3_isolated(app_data_root: &Path, instance_id: &ProviderInstanceId) -> Self {
        let root = app_data_root.join("instances").join(instance_id.as_str());
        Self::under(root, StorageLayout::T3Isolated)
    }

    /// Plans the reserved native-primary layout using the host home directory.
    pub fn native_primary(
        app_data_root: &Path,
        instance_id: &ProviderInstanceId,
        host_home: Option<&Path>,
    ) -> Self {
        let root = app_data_root.join("instances").join(instance_id.as_str());
        let home = host_home
            .map(Path::to_path_buf)
            .unwrap_or_else(|| root.join("home"));
        Self {
            layout: StorageLayout::NativePrimary,
            config: root.join("config"),
            data: root.join("data"),
            cache: root.join("cache"),
            tmp: root.join("tmp"),
            root,
            home,
        }
    }

    fn under(root: PathBuf, layout: StorageLayout) -> Self {
        Self {
            home: root.join("home"),
            config: root.join("config"),
            data: root.join("data"),
            cache: root.join("cache"),
            tmp: root.join("tmp"),
            root,
            layout,
        }
    }

    /// Returns the layout strategy that produced this plan.
    pub const fn layout(&self) -> StorageLayout {
        self.layout
    }

    /// Returns the instance root directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Returns the isolated home directory.
    pub fn home(&self) -> &Path {
        &self.home
    }

    /// Returns the isolated configuration directory.
    pub fn config(&self) -> &Path {
        &self.config
    }

    /// Returns the isolated data directory.
    pub fn data(&self) -> &Path {
        &self.data
    }

    /// Returns the isolated cache directory.
    pub fn cache(&self) -> &Path {
        &self.cache
    }

    /// Returns the isolated temporary directory.
    pub fn tmp(&self) -> &Path {
        &self.tmp
    }

    /// Returns the environment variables that pin the child process to this layout.
    pub fn environment(&self) -> BTreeMap<String, String> {
        let mut env = BTreeMap::new();
        if self.layout == StorageLayout::T3Isolated {
            env.insert("HOME".to_string(), display(&self.home));
            env.insert("XDG_CONFIG_HOME".to_string(), display(&self.config));
            env.insert("XDG_DATA_HOME".to_string(), display(&self.data));
            env.insert("XDG_CACHE_HOME".to_string(), display(&self.cache));
            env.insert("TMPDIR".to_string(), display(&self.tmp));
        } else {
            env.insert("HOME".to_string(), display(&self.home));
        }
        env
    }

    /// Creates every directory in the plan.
    pub fn prepare(&self) -> io::Result<()> {
        for dir in [
            &self.root,
            &self.home,
            &self.config,
            &self.data,
            &self.cache,
            &self.tmp,
        ] {
            std::fs::create_dir_all(dir)?;
        }
        Ok(())
    }

    /// Returns true when `path` lives under the planned root.
    pub fn contains(&self, path: &Path) -> bool {
        path.starts_with(&self.root)
    }
}

/// Plans the directory layout declared by an instance configuration.
pub fn plan_layout(
    app_data_root: &Path,
    instance_id: &ProviderInstanceId,
    layout: StorageLayout,
    host_home: Option<&Path>,
) -> SandboxPlan {
    match layout {
        StorageLayout::T3Isolated => SandboxPlan::t3_isolated(app_data_root, instance_id),
        StorageLayout::NativePrimary => {
            SandboxPlan::native_primary(app_data_root, instance_id, host_home)
        }
    }
}

fn display(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[cfg(test)]
#[path = "layout_tests.rs"]
mod tests;
