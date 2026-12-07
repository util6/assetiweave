//! Assembles the first-party built-in provider adapters for a host composition root.
//!
//! Both the desktop resident host and the `aiwc` CLI need the same four adapters
//! (Claude, Codex, Antigravity, Generic ACP) registered onto their
//! `agent_providers::ProviderService`. That glue lives here — the only crate that
//! knows how to construct the engine drivers — so the two roots do not each
//! hand-roll the driver set.

use std::path::PathBuf;
use std::sync::Arc;

use agent_contracts::ProviderAdapter;

use super::antigravity::{AgyAcpTransportFactory, AntigravityDriver, AntigravityInstallation};
use super::claude::ClaudeDriver;
use super::codex::CodexDriver;
use super::generic_acp::GenericAcpDriver;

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
            Arc::new(AgyAcpTransportFactory),
        )),
    ]
}

#[cfg(test)]
#[path = "builtin_tests.rs"]
mod tests;
