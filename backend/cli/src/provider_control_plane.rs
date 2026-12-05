//! Provider control-plane bootstrap for the `aiwc` CLI (#378).
//!
//! One-shot CLI processes still open the independent `control_plane.sqlite`,
//! register the four built-in adapters, idempotently seed their default
//! instances, and prime the execution bridge cache so the process can route AI
//! work through the same control plane as the desktop host. The full
//! `aiwc provider` command tree lives in #381 and consumes [`CliProviderHandle`].

use std::sync::Arc;

use agent_engine::drivers::builtin::builtin_provider_adapters;
use agent_providers::{AssetCoreExecutionBridge, ProviderService, ProviderServiceOptions};
use anyhow::{Context, Result};

/// The booted control plane: the service (for #381 command operations) and its
/// execution bridge (installed as the CLI's single `AgentExecutionPort`).
pub(crate) struct CliProviderHandle {
    pub(crate) service: Arc<ProviderService>,
    pub(crate) execution_bridge: Arc<AssetCoreExecutionBridge>,
}

/// Opens and primes the provider control plane using env-driven default paths.
pub(crate) async fn bootstrap() -> Result<CliProviderHandle> {
    let service = Arc::new(
        ProviderService::open(ProviderServiceOptions::default())
            .await
            .context("failed to open the provider control plane")?,
    );

    let paths = service.paths();
    let adapters = builtin_provider_adapters(
        paths.home_dir.join("generic-acp"),
        paths.home_dir.join("antigravity"),
        paths.managed_runtimes_dir.join("antigravity-acp"),
    );
    for adapter in adapters {
        service.register_adapter(adapter);
    }

    service
        .ensure_builtin_provider_instances()
        .await
        .context("failed to seed built-in provider instances")?;

    let execution_bridge = service.execution_bridge();
    execution_bridge
        .refresh_cache()
        .await
        .context("failed to prime the provider execution bridge")?;

    Ok(CliProviderHandle {
        service,
        execution_bridge,
    })
}
