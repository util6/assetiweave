//! Composition-root glue for the independent provider control plane (#378).
//!
//! The desktop resident host, its `--startup-self-check` branch, and the `aiwc`
//! CLI all boot the same way: open `control_plane.sqlite`, register the four
//! first-class built-in adapters, idempotently seed their default instances, and
//! prime the execution bridge cache so the synchronous `*_cached` reads are not
//! empty on first use. The bridge is then installed as the single
//! `AgentExecutionPort` on the process runtime by the caller.

use std::sync::Arc;

use agent_engine::drivers::builtin::builtin_provider_adapters;
use agent_providers::{AssetCoreExecutionBridge, ProviderService, ProviderServiceOptions};

/// A booted control plane: the service plus its execution bridge.
pub(crate) struct ProviderBootstrap {
    pub(crate) service: Arc<ProviderService>,
    pub(crate) execution_bridge: Arc<AssetCoreExecutionBridge>,
}

/// Opens and primes the provider control plane using the default (env-driven)
/// `ControlPlanePaths`, so `ASSETIWEAVE_HOME` isolates tests and dev runs.
pub(crate) async fn bootstrap_provider_service() -> Result<ProviderBootstrap, String> {
    let service = Arc::new(
        ProviderService::open(ProviderServiceOptions::default())
            .await
            .map_err(|error| format!("failed to open the provider control plane: {error}"))?,
    );

    register_builtin_drivers(&service);

    service
        .ensure_builtin_provider_instances()
        .await
        .map_err(|error| format!("failed to seed built-in provider instances: {error}"))?;

    let execution_bridge = service.execution_bridge();
    // The bridge's cached reads are a snapshot refreshed from status rows; without
    // this prime, `list_available_targets` and the `*_cached` methods are empty.
    execution_bridge
        .refresh_cache()
        .await
        .map_err(|error| format!("failed to prime the provider execution bridge: {error}"))?;

    Ok(ProviderBootstrap {
        service,
        execution_bridge,
    })
}

fn register_builtin_drivers(service: &ProviderService) {
    let paths = service.paths();
    let adapters = builtin_provider_adapters(
        paths.home_dir.join("generic-acp"),
        paths.home_dir.join("antigravity"),
        paths.managed_runtimes_dir.join("antigravity-acp"),
    );
    for adapter in adapters {
        service.register_adapter(adapter);
    }
}
