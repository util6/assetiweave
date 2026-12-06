//! Provider control-plane bootstrap for the `aiwc` CLI (#378).
//!
//! One-shot CLI processes still open the independent `control_plane.sqlite`
//! through the shared `bootstrap_control_plane` helper so the process routes AI
//! work through the same control plane as the desktop host.

use agent_engine::drivers::builtin::builtin_provider_adapters;
use agent_providers::{
    bootstrap::{bootstrap_control_plane, ControlPlaneBootstrap},
    ProviderServiceOptions,
};
use anyhow::{Context, Result};

pub(crate) type CliProviderHandle = ControlPlaneBootstrap;

/// Opens and primes the provider control plane using env-driven default paths.
pub(crate) async fn bootstrap() -> Result<CliProviderHandle> {
    bootstrap_control_plane(ProviderServiceOptions::default(), false, |paths| {
        builtin_provider_adapters(
            paths.home_dir.join("generic-acp"),
            paths.home_dir.join("antigravity"),
            paths.managed_runtimes_dir.join("antigravity-acp"),
        )
    })
    .await
    .context("failed to bootstrap the provider control plane")
}
