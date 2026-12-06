//! Composition-root glue for the independent provider control plane (#378).
//!
//! The desktop resident host, its `--startup-self-check` branch, and the `aiwc`
//! CLI all boot through `agent_providers::bootstrap::bootstrap_control_plane`
//! with the same four built-in adapters. The desktop root enables host PATH
//! runtime discovery so installed CLIs appear on first launch without spawning
//! any subprocesses.

use agent_engine::drivers::builtin::builtin_provider_adapters;
use agent_providers::{
    bootstrap::{bootstrap_control_plane, ControlPlaneBootstrap},
    ProviderServiceOptions,
};

pub(crate) type ProviderBootstrap = ControlPlaneBootstrap;

/// Opens and primes the provider control plane using the default (env-driven)
/// `ControlPlanePaths`, so `ASSETIWEAVE_HOME` isolates tests and dev runs.
pub(crate) async fn bootstrap_provider_service() -> Result<ProviderBootstrap, String> {
    bootstrap_control_plane(ProviderServiceOptions::default(), true, |paths| {
        builtin_provider_adapters(
            paths.home_dir.join("generic-acp"),
            paths.home_dir.join("antigravity"),
            paths.managed_runtimes_dir.join("antigravity-acp"),
        )
    })
    .await
    .map_err(|error| format!("failed to bootstrap the provider control plane: {error}"))
}
