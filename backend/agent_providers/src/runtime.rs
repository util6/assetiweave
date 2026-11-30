use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use agent_contracts::DriverKind;
use async_trait::async_trait;

use crate::error::ProviderServiceError;

/// Progress frame emitted by long-running runtime maintenance (S06 maps it to
/// the desktop task center / ADR-0017 pipeline).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderProgress {
    pub phase: String,
    pub completed: u64,
    pub total: Option<u64>,
    pub message: Option<String>,
}

pub type ProgressCallback = Arc<dyn Fn(ProviderProgress) + Send + Sync>;

/// Locates a driver runtime on the host without spawning provider sessions.
pub trait RuntimeProbe: Send + Sync {
    fn locate(&self, driver: &DriverKind) -> Option<PathBuf>;
}

/// Default `PATH`-based runtime probe.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemRuntimeProbe;

impl RuntimeProbe for SystemRuntimeProbe {
    fn locate(&self, driver: &DriverKind) -> Option<PathBuf> {
        runtime_binary_candidates(driver)
            .iter()
            .find_map(|candidate| which::which(candidate).ok())
    }
}

fn runtime_binary_candidates(driver: &DriverKind) -> Vec<String> {
    match driver {
        DriverKind::Antigravity => vec!["antigravity".to_string(), "agy".to_string()],
        DriverKind::Codex => vec!["codex".to_string()],
        DriverKind::Claude => vec!["claude".to_string()],
        DriverKind::GenericAcp => Vec::new(),
        DriverKind::Custom(slug) => vec![slug.clone()],
    }
}

/// Source payload accepted by managed runtime installation.
#[derive(Clone, Debug)]
pub struct ManagedRuntimeSource {
    /// Local binary to install. Downloading/extracting an archive is a host
    /// concern handled by an injected [`RuntimeInstaller`] in S06.
    pub binary_path: PathBuf,
    pub version: Option<String>,
}

/// Installs a managed runtime into the app-owned runtime directory.
#[async_trait]
pub trait RuntimeInstaller: Send + Sync {
    async fn install(
        &self,
        driver: &DriverKind,
        destination_dir: &Path,
        source: &ManagedRuntimeSource,
        progress: Option<&ProgressCallback>,
    ) -> Result<PathBuf, ProviderServiceError>;
}

/// Default installer that copies a local binary into the managed directory.
#[derive(Clone, Copy, Debug, Default)]
pub struct CopyRuntimeInstaller;

#[async_trait]
impl RuntimeInstaller for CopyRuntimeInstaller {
    async fn install(
        &self,
        _driver: &DriverKind,
        destination_dir: &Path,
        source: &ManagedRuntimeSource,
        progress: Option<&ProgressCallback>,
    ) -> Result<PathBuf, ProviderServiceError> {
        emit_progress(progress, "preparing", 0, Some(2), None);
        let file_name = source
            .binary_path
            .file_name()
            .ok_or_else(|| ProviderServiceError::invalid("runtime source has no file name"))?;
        tokio::fs::create_dir_all(destination_dir).await?;
        let target = destination_dir.join(file_name);
        emit_progress(
            progress,
            "copying",
            1,
            Some(2),
            Some(file_name.to_string_lossy().into()),
        );
        tokio::fs::copy(&source.binary_path, &target).await?;
        restrict_executable(&target)?;
        emit_progress(progress, "finalizing", 2, Some(2), None);
        Ok(target)
    }
}

fn emit_progress(
    progress: Option<&ProgressCallback>,
    phase: &str,
    completed: u64,
    total: Option<u64>,
    message: Option<String>,
) {
    if let Some(progress) = progress {
        progress(ProviderProgress {
            phase: phase.to_string(),
            completed,
            total,
            message,
        });
    }
}

#[cfg(unix)]
fn restrict_executable(path: &Path) -> Result<(), ProviderServiceError> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?;
    Ok(())
}

#[cfg(not(unix))]
fn restrict_executable(_path: &Path) -> Result<(), ProviderServiceError> {
    Ok(())
}

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod tests;
