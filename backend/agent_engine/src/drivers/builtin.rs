//! Assembles the first-party built-in provider adapters for a host composition root.
//!
//! Both the desktop resident host and the `aiwc` CLI need the same four adapters
//! (Claude, Codex, Antigravity, Generic ACP) registered onto their
//! `agent_providers::ProviderService`. That glue lives here — the only crate that
//! knows how to construct the engine drivers — so the two roots do not each
//! hand-roll the driver set.

use std::path::PathBuf;
use std::sync::Arc;

use agent_contracts::{ProviderAdapter, ProviderError};

use super::antigravity::{
    AntigravityDriver, AntigravityInstallation, AntigravityLaunchPlan, AntigravityTransport,
    AntigravityTransportFactory,
};
use super::claude::ClaudeDriver;
use super::codex::CodexDriver;
use super::generic_acp::GenericAcpDriver;

/// Placeholder Antigravity transport used until the live ACP transport is wired
/// end-to-end. Registration and passive probing work; opening a live session
/// surfaces an explicit unsupported error rather than silently hanging.
#[derive(Debug, Default)]
pub struct UnavailableAntigravityTransportFactory;

impl AntigravityTransportFactory for UnavailableAntigravityTransportFactory {
    fn spawn(
        &self,
        _plan: &AntigravityLaunchPlan,
    ) -> Result<Arc<dyn AntigravityTransport>, ProviderError> {
        Err(ProviderError::UnsupportedCapability {
            capability: "antigravity_acp_transport".to_string(),
            message: "The live Antigravity ACP transport is not available in this build."
                .to_string(),
        })
    }
}

/// Builds one adapter per first-class built-in driver.
///
/// `generic_acp_app_data_root`, `antigravity_state_dir`, and
/// `antigravity_managed_root` are host-chosen directories (typically under the
/// control-plane home); they are captured but produce no filesystem I/O here.
pub fn builtin_provider_adapters(
    generic_acp_app_data_root: impl Into<PathBuf>,
    antigravity_state_dir: impl Into<PathBuf>,
    antigravity_managed_root: impl Into<PathBuf>,
) -> Vec<Arc<dyn ProviderAdapter>> {
    vec![
        Arc::new(ClaudeDriver::new()),
        Arc::new(CodexDriver::new()),
        Arc::new(GenericAcpDriver::new(generic_acp_app_data_root)),
        Arc::new(AntigravityDriver::new(
            antigravity_state_dir,
            AntigravityInstallation::new(antigravity_managed_root.into()),
            Arc::new(UnavailableAntigravityTransportFactory),
        )),
    ]
}

#[cfg(test)]
#[path = "builtin_tests.rs"]
mod tests;
