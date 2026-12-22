use crate::backend::domain::{AppKind, TargetProfileDescriptor};
use crate::backend::infrastructure::{InfraError, InfraResult};
use std::path::Path;

include!(concat!(env!("OUT_DIR"), "/builtin_target_descriptors.rs"));

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetCatalog {
    descriptors: Vec<TargetProfileDescriptor>,
}

impl TargetCatalog {
    #[cfg(any(test, feature = "test-support"))]
    pub fn builtin() -> InfraResult<Self> {
        Self::from_descriptors(Self::builtin_descriptors()?)
    }

    pub fn load_with_overrides(directory: &Path) -> InfraResult<Self> {
        std::fs::create_dir_all(directory).map_err(InfraError::external)?;
        Self::load_with_overrides_inner(directory)
    }

    /// Pure read-only variant: never creates the overrides directory on disk.
    pub fn load_with_overrides_readonly(directory: &Path) -> InfraResult<Self> {
        if !directory.is_dir() {
            return Self::from_descriptors(Self::builtin_descriptors()?);
        }
        Self::load_with_overrides_inner(directory)
    }

    fn load_with_overrides_inner(directory: &Path) -> InfraResult<Self> {
        let mut descriptors = Self::builtin_descriptors()?
            .into_iter()
            .map(|descriptor| (descriptor.id.clone(), descriptor))
            .collect::<std::collections::BTreeMap<_, _>>();
        let mut files = std::fs::read_dir(directory)
            .map_err(InfraError::external)?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().and_then(|value| value.to_str()) == Some("json"))
            .collect::<Vec<_>>();
        files.sort();
        if files.len() > 256 {
            return Err(InfraError::Validation(
                "target provider override directory contains more than 256 JSON files".to_string(),
            ));
        }
        for path in files {
            let metadata = std::fs::symlink_metadata(&path).map_err(InfraError::external)?;
            if !metadata.is_file() || metadata.file_type().is_symlink() {
                return Err(InfraError::Validation(format!(
                    "target provider override must be a regular file: {}",
                    path.display()
                )));
            }
            if metadata.len() > 256 * 1024 {
                return Err(InfraError::Validation(format!(
                    "target provider override exceeds 256 KiB: {}",
                    path.display()
                )));
            }
            let content = std::fs::read_to_string(&path).map_err(InfraError::external)?;
            let descriptor: TargetProfileDescriptor =
                serde_json::from_str(&content).map_err(|error| {
                    InfraError::Validation(format!(
                        "invalid target provider override {}: {error}",
                        path.display()
                    ))
                })?;
            descriptors.insert(descriptor.id.clone(), descriptor);
        }
        Self::from_descriptors(descriptors.into_values().collect())
    }

    fn builtin_descriptors() -> InfraResult<Vec<TargetProfileDescriptor>> {
        BUILTIN_TARGET_DESCRIPTORS
            .iter()
            .map(|source| {
                serde_json::from_str(source)
                    .map_err(|error| InfraError::External(error.to_string()))
            })
            .collect::<InfraResult<Vec<TargetProfileDescriptor>>>()
    }

    pub fn from_descriptors(descriptors: Vec<TargetProfileDescriptor>) -> InfraResult<Self> {
        let mut ids = std::collections::BTreeSet::new();
        let mut normalized_targets = std::collections::BTreeMap::<String, String>::new();
        for descriptor in &descriptors {
            if descriptor.id.trim().is_empty() || !ids.insert(descriptor.id.clone()) {
                return Err(InfraError::Validation(format!(
                    "target provider descriptor id is empty or duplicated: {}",
                    descriptor.id
                )));
            }
            if descriptor.name.trim().is_empty() {
                return Err(InfraError::Validation(format!(
                    "target provider descriptor name is empty: {}",
                    descriptor.id
                )));
            }
            let mut target_keys = std::collections::BTreeSet::new();
            for target in &descriptor.default_targets {
                let path = target.path.trim();
                if path.is_empty() {
                    return Err(InfraError::Validation(format!(
                        "target provider descriptor has an empty target path: {}",
                        descriptor.id
                    )));
                }
                let key = format!("{:?}\u{0}{path}", target.asset_kind);
                if !target_keys.insert(key) {
                    return Err(InfraError::Validation(format!(
                        "target provider descriptor has a duplicated target path: {}",
                        descriptor.id
                    )));
                }
                let normalized_path = Self::target_path_conflict_key(path)?;
                if let Some(existing_provider) = normalized_targets.get(&normalized_path) {
                    if existing_provider != &descriptor.id {
                        return Err(InfraError::Validation(format!(
                            "target provider descriptors share the same target path: {} and {} ({path})",
                            existing_provider, descriptor.id
                        )));
                    }
                } else {
                    normalized_targets.insert(normalized_path, descriptor.id.clone());
                }
            }
        }
        Ok(Self { descriptors })
    }

    pub fn descriptors(&self) -> &[TargetProfileDescriptor] {
        &self.descriptors
    }

    pub fn descriptor(&self, provider_id: &str) -> Option<&TargetProfileDescriptor> {
        self.descriptors
            .iter()
            .find(|descriptor| descriptor.id == provider_id)
    }

    pub fn require_descriptor(&self, provider_id: &str) -> InfraResult<&TargetProfileDescriptor> {
        self.descriptor(provider_id).ok_or_else(|| {
            InfraError::NotFound(format!(
                "target_provider_missing: target provider is not available: {provider_id}"
            ))
        })
    }

    pub fn target_path_conflict_key(path: &str) -> InfraResult<String> {
        let expanded = crate::backend::infrastructure::path_utils::expand_path(path)?;
        let mut normalized = std::path::PathBuf::from(std::path::MAIN_SEPARATOR.to_string());
        for component in expanded.components() {
            match component {
                std::path::Component::RootDir | std::path::Component::Prefix(_) => {}
                std::path::Component::CurDir => {}
                std::path::Component::ParentDir => {
                    normalized.pop();
                }
                std::path::Component::Normal(value) => normalized.push(value),
            }
        }
        normalized.to_str().map(|s| s.to_string()).ok_or_else(|| {
            crate::backend::infrastructure::InfraError::Validation(format!(
                "target path contains invalid UTF-8 characters: {path}"
            ))
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn builtin_for_tests() -> InfraResult<Self> {
        Self::builtin()
    }
}

#[cfg(test)]
#[path = "target_catalog_tests.rs"]
mod tests;

pub fn detect_target_provider(
    path: &Path,
    catalog: &TargetCatalog,
) -> Option<(String, Option<AppKind>)> {
    let filesystem = crate::backend::infrastructure::host_filesystem::HostFilesystem::current();
    let mut matches = catalog
        .descriptors()
        .iter()
        .flat_map(|descriptor| {
            descriptor.default_targets.iter().filter_map(|target| {
                let target_path =
                    crate::backend::infrastructure::path_utils::expand_path(&target.path).ok()?;
                filesystem.is_within(path, &target_path).then(|| {
                    (
                        target_path.components().count(),
                        descriptor.id.clone(),
                        descriptor.app_kind_compat,
                    )
                })
            })
        })
        .collect::<Vec<_>>();
    let max_depth = matches.iter().map(|candidate| candidate.0).max()?;
    matches.retain(|candidate| candidate.0 == max_depth);
    let provider_ids = matches
        .iter()
        .map(|candidate| candidate.1.as_str())
        .collect::<std::collections::BTreeSet<_>>();
    if provider_ids.len() > 1 {
        return None;
    }
    matches
        .into_iter()
        .next()
        .map(|(_, provider_id, app_kind)| (provider_id, app_kind))
}
