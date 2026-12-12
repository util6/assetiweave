//! First-class OpenCode ACP driver.
//!
//! OpenCode speaks plain ACP, so the protocol implementation is the generic ACP driver's. This
//! module owns the directory split: `XDG_CONFIG_HOME` stays on the host's native config root
//! (every mounted Skill and global setting stays shared) while `XDG_DATA_HOME` points at a
//! managed per-instance directory, so two OAuth identities never collide inside one SQLite
//! store. `HOME` is never rewritten.

pub mod home;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use agent_contracts::{
    CapabilityProbe, DriverKind, ModelDescriptor, OpenSessionRequest, ProbeMode, ProviderAdapter,
    ProviderCapabilities, ProviderError, ProviderInstanceConfig, ProviderSession,
    ProviderStatusSnapshot,
};
use async_trait::async_trait;

use super::generic_acp::driver::{DriverEnvironmentPolicy, GenericAcpDriver};

use home::{
    apply_opencode_environment, native_config_dir, prepare_opencode_data,
    resolve_opencode_data_layout, OpenCodeDataLayout, OPENCODE_SANDBOX_LAYOUT,
};

/// Environment policy applied last for every OpenCode child process.
struct OpenCodeEnvironmentPolicy {
    host_home: PathBuf,
}

impl DriverEnvironmentPolicy for OpenCodeEnvironmentPolicy {
    fn apply(&self, env: &mut BTreeMap<String, String>, config: &ProviderInstanceConfig) {
        let layout = resolve_opencode_data_layout(config, &self.host_home);
        apply_opencode_environment(env, &layout);
    }
}

/// OpenCode driver: an isolated-data ACP driver with a vendor-owned environment policy.
pub struct OpenCodeDriver {
    inner: GenericAcpDriver,
    host_home: PathBuf,
}

impl OpenCodeDriver {
    /// Builds a driver rooted at `app_data_root`, using `host_home` as the native anchor.
    pub fn new(app_data_root: impl Into<PathBuf>, host_home: impl Into<PathBuf>) -> Self {
        let host_home = host_home.into();
        let inner = GenericAcpDriver::new(app_data_root)
            .with_driver_kind(DriverKind::OpenCode)
            .with_sandbox_layout(OPENCODE_SANDBOX_LAYOUT, Some(native_config_dir(&host_home)))
            .with_environment_policy(Arc::new(OpenCodeEnvironmentPolicy {
                host_home: host_home.clone(),
            }));
        Self { inner, host_home }
    }

    fn layout(&self, config: &ProviderInstanceConfig) -> OpenCodeDataLayout {
        resolve_opencode_data_layout(config, &self.host_home)
    }

    fn prepare(&self, config: &ProviderInstanceConfig) -> Result<(), ProviderError> {
        prepare_opencode_data(&self.layout(config)).map_err(|error| {
            ProviderError::RuntimeUnavailable {
                message: format!("cannot prepare OpenCode managed data directory: {error}"),
            }
        })
    }
}

#[async_trait]
impl ProviderAdapter for OpenCodeDriver {
    fn driver_kind(&self) -> DriverKind {
        DriverKind::OpenCode
    }

    async fn capabilities(
        &self,
        config: &ProviderInstanceConfig,
    ) -> Result<ProviderCapabilities, ProviderError> {
        self.inner.capabilities(config).await
    }

    async fn probe_capabilities(
        &self,
        config: &ProviderInstanceConfig,
    ) -> Result<CapabilityProbe, ProviderError> {
        self.prepare(config)?;
        self.inner.probe_capabilities(config).await
    }

    async fn probe_status(
        &self,
        config: &ProviderInstanceConfig,
        mode: ProbeMode,
    ) -> Result<ProviderStatusSnapshot, ProviderError> {
        self.prepare(config)?;
        self.inner.probe_status(config, mode).await
    }

    async fn discover_models(
        &self,
        config: &ProviderInstanceConfig,
    ) -> Result<Vec<ModelDescriptor>, ProviderError> {
        self.prepare(config)?;
        self.inner.discover_models(config).await
    }

    async fn open_session(
        &self,
        input: OpenSessionRequest,
    ) -> Result<Box<dyn ProviderSession>, ProviderError> {
        self.prepare(&input.instance_config)?;
        self.inner.open_session(input).await
    }
}

#[cfg(test)]
#[path = "opencode_tests.rs"]
mod tests;
