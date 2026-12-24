//! Provider control-plane bootstrap for the `aiwc` CLI (#378).
//!
//! One-shot CLI processes still open the independent `control_plane.sqlite`
//! through the shared `bootstrap_control_plane` helper so the process routes AI
//! work through the same control plane as the desktop host.

use std::sync::Arc;

use agent_engine::drivers::builtin::builtin_provider_adapters;
use agent_providers::{
    bootstrap::{bootstrap_control_plane, ControlPlaneBootstrap},
    ProviderServiceOptions,
};
use anyhow::{Context, Result};
use asset_service::conversations::{MainDbManagedStreamPort, MainDbSessionBirthSink};

pub(crate) type CliProviderHandle = ControlPlaneBootstrap;

/// Opens and primes the provider control plane using env-driven default paths.
///
/// `main_pool_port` is the adapter over the main AssetIWeave database: it is what lets an
/// `IsolatedData` instance register and remove its `conversation_streams` row. Taking the
/// concrete adapter rather than a raw pool keeps `sqlx` out of this crate's dependency list.
pub(crate) async fn bootstrap(
    main_pool_port: MainDbManagedStreamPort,
    birth_sink: Arc<MainDbSessionBirthSink>,
) -> Result<CliProviderHandle> {
    use tracing::Instrument;
    let options = ProviderServiceOptions {
        managed_stream_port: Some(Arc::new(main_pool_port)),
        probe_session_sink: Some(birth_sink),
        ..ProviderServiceOptions::default()
    };
    async move {
        bootstrap_control_plane(options, false, |paths| {
            builtin_provider_adapters(
                paths.home_dir.join("generic-acp"),
                paths.home_dir.join("antigravity"),
                paths.managed_runtimes_dir.join("antigravity-acp"),
                paths
                    .home_dir
                    .join("local-data")
                    .join("provider-accounts")
                    .join("antigravity"),
            )
        })
        .await
        .context("failed to bootstrap the provider control plane")
    }
    .instrument(tracing::info_span!("assetiweave.bootstrap.control_plane"))
    .await
}
