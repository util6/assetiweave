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

use super::antigravity::{
    AgyAcpTransportFactory, AntigravityDriver, AntigravityInstallation, AntigravityPlatform,
};
use super::claude::ClaudeDriver;
use super::codebuddy::CodeBuddyDriver;
use super::codex::CodexDriver;
use super::direct_http::DirectHttpDriver;
use super::generic_acp::GenericAcpDriver;
use super::opencode::OpenCodeDriver;

/// Builds one adapter per first-class built-in driver.
///
/// `generic_acp_app_data_root`, `antigravity_state_dir`, and
/// `antigravity_managed_root` are host-chosen directories (typically under the
/// control-plane home); they are captured but produce no filesystem I/O here.
pub fn builtin_provider_adapters(
    generic_acp_app_data_root: impl Into<PathBuf>,
    antigravity_state_dir: impl Into<PathBuf>,
    antigravity_managed_root: impl Into<PathBuf>,
    antigravity_accounts_root: impl Into<PathBuf>,
) -> Vec<Arc<dyn ProviderAdapter>> {
    let host_home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"));
    let app_data_root: PathBuf = generic_acp_app_data_root.into();
    vec![
        Arc::new(ClaudeDriver::new()),
        Arc::new(CodexDriver::new()),
        Arc::new(GenericAcpDriver::new(app_data_root.clone())),
        Arc::new(AntigravityDriver::new(
            antigravity_state_dir,
            antigravity_accounts_root,
            AntigravityInstallation::new(antigravity_managed_root.into())
                .with_fallback_search_dirs(AntigravityInstallation::default_host_search_dirs(
                    AntigravityPlatform::current(),
                )),
            Arc::new(AgyAcpTransportFactory),
        )),
        Arc::new(CodeBuddyDriver::new(
            app_data_root.clone(),
            host_home.clone(),
        )),
        Arc::new(OpenCodeDriver::new(app_data_root, host_home)),
        Arc::new(DirectHttpDriver::new()),
    ]
}

#[cfg(test)]
#[path = "builtin_tests.rs"]
mod tests;
