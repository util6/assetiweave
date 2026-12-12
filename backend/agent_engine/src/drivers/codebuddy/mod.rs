//! First-class CodeBuddy ACP driver.
//!
//! CodeBuddy speaks plain ACP, so the protocol implementation is the generic ACP driver's. What
//! this module owns is everything vendor-specific: the per-instance in-memory token, the
//! region-aware endpoint switch, the legacy token-descriptor strip list and the thin
//! `CODEBUDDY_CONFIG_DIR` overlay that keeps the machine's default sign-in untouched.

pub mod env;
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
use crate::sandbox::SandboxLayout;

use env::apply_codebuddy_environment;
use home::{materialize_codebuddy_overlay, resolve_codebuddy_home_layout, CodeBuddyHomeLayout};

/// Environment policy applied last for every CodeBuddy child process.
struct CodeBuddyEnvironmentPolicy {
    host_home: PathBuf,
}

impl DriverEnvironmentPolicy for CodeBuddyEnvironmentPolicy {
    fn apply(&self, env: &mut BTreeMap<String, String>, config: &ProviderInstanceConfig) {
        let layout = resolve_codebuddy_home_layout(config, &self.host_home);
        apply_codebuddy_environment(env, config, &layout);
    }
}

/// CodeBuddy driver: an auth-overlay ACP driver with a vendor-owned environment policy.
pub struct CodeBuddyDriver {
    inner: GenericAcpDriver,
    host_home: PathBuf,
}

impl CodeBuddyDriver {
    /// Builds a driver rooted at `app_data_root`, using `host_home` as the native anchor.
    pub fn new(app_data_root: impl Into<PathBuf>, host_home: impl Into<PathBuf>) -> Self {
        let host_home = host_home.into();
        let inner = GenericAcpDriver::new(app_data_root)
            .with_driver_kind(DriverKind::CodeBuddy)
            .with_sandbox_layout(SandboxLayout::AuthOverlay, None)
            .with_environment_policy(Arc::new(CodeBuddyEnvironmentPolicy {
                host_home: host_home.clone(),
            }));
        Self { inner, host_home }
    }

    fn layout(&self, config: &ProviderInstanceConfig) -> CodeBuddyHomeLayout {
        resolve_codebuddy_home_layout(config, &self.host_home)
    }

    /// Materializes the thin overlay before any child is spawned.
    ///
    /// A structured conflict here (copied overlay, symlinked credential) must abort the launch
    /// rather than degrade into a shared-sign-in session.
    fn prepare(&self, config: &ProviderInstanceConfig) -> Result<(), ProviderError> {
        materialize_codebuddy_overlay(&self.layout(config)).map_err(|error| {
            ProviderError::RuntimeUnavailable {
                message: format!("cannot prepare CodeBuddy overlay: {error}"),
            }
        })
    }
}

#[async_trait]
impl ProviderAdapter for CodeBuddyDriver {
    fn driver_kind(&self) -> DriverKind {
        DriverKind::CodeBuddy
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
#[path = "codebuddy_tests.rs"]
mod tests;
