use crate::infra::target_catalog::TargetCatalog;
use asset_core::infrastructure::extensions::RegistrySnapshot;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Skills 业务切片运行态容器。
pub struct SkillsRuntime {
    target_catalog_dir: PathBuf,
    target_catalog: RegistrySnapshot<TargetCatalog>,
}

impl SkillsRuntime {
    pub fn new(target_catalog_dir: PathBuf, target_catalog: TargetCatalog) -> Arc<Self> {
        Arc::new(Self {
            target_catalog_dir,
            target_catalog: RegistrySnapshot::new(target_catalog),
        })
    }

    pub fn target_catalog(&self) -> Arc<TargetCatalog> {
        self.target_catalog.load()
    }

    pub fn target_catalog_dir(&self) -> &Path {
        &self.target_catalog_dir
    }

    pub fn publish_target_catalog(&self, catalog: TargetCatalog) -> Arc<TargetCatalog> {
        self.target_catalog.replace(catalog);
        self.target_catalog.load()
    }
}
