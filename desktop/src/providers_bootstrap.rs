//! Composition-root glue for the independent provider control plane (#378).
//!
//! The desktop resident host, its `--startup-self-check` branch, and the `aiwc`
//! CLI all boot through `agent_providers::bootstrap::bootstrap_control_plane`
//! with the same four built-in adapters. The desktop root enables host PATH
//! runtime discovery so installed CLIs appear on first launch without spawning
//! any subprocesses.
//!
//! # The managed-stream port
//!
//! An `IsolatedData` provider instance owns a managed data root the main database has to know
//! about. `agent_providers` cannot reach `asset_core`, so the caller hands the main pool in here
//! and this module builds the adapter behind
//! [`ManagedConversationStreamPort`](agent_contracts::ManagedConversationStreamPort).
//!
//! Injecting it at this single function — rather than at each of the three `lib.rs` call sites —
//! is deliberate: a new boot path cannot silently forget it.

use std::sync::Arc;

use agent_engine::drivers::builtin::builtin_provider_adapters;
use agent_providers::{
    bootstrap::{bootstrap_control_plane, ControlPlaneBootstrap},
    ProviderServiceOptions,
};
use asset_service::conversations::{MainDbManagedStreamPort, MainDbSessionBirthSink};

pub(crate) type ProviderBootstrap = ControlPlaneBootstrap;

/// Opens and primes the provider control plane using the default (env-driven)
/// `ControlPlanePaths`, so `ASSETIWEAVE_HOME` isolates tests and dev runs.
///
/// `main_pool` / `tenant_id` address the main AssetIWeave database that owns
/// `conversation_streams`; the port built from them is what lets an `IsolatedData` instance
/// register and remove its stream row.
pub(crate) async fn bootstrap_provider_service(
    main_pool: sqlx::SqlitePool,
    _tenant_id: &str,
) -> Result<ProviderBootstrap, String> {
    let options = ProviderServiceOptions {
        managed_stream_port: Some(Arc::new(MainDbManagedStreamPort::new(main_pool.clone()))),
        probe_session_sink: Some(Arc::new(MainDbSessionBirthSink::new(main_pool))),
        ..ProviderServiceOptions::default()
    };
    bootstrap_control_plane(options, true, |paths| {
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
    .map_err(|error| format!("failed to bootstrap the provider control plane: {error}"))
}
