//! `providers` Tauri command surface — the desktop control plane for the
//! independent provider runtime workspace (#379).
//!
//! Every command in this module talks to [`AppState::provider_service`] (the
//! `control_plane.sqlite` service). Read-side commands are pure cached
//! projections (zero child processes); only an explicit user-triggered probe
//! (`check_provider_runtime`) spawns provider subprocesses, and it does so
//! through the ADR-0017 task pipeline so the UI never blocks on the handshake.
//!
//! [`AppState::provider_service`]: crate::adapters::app_state::AppState

#[macro_use]
pub(crate) mod accounts;
#[macro_use]
pub(crate) mod check;
#[macro_use]
pub(crate) mod custom;
#[macro_use]
pub(crate) mod import;
#[macro_use]
pub(crate) mod instances;
#[macro_use]
pub(crate) mod lifecycle;
mod lifecycle_support;
#[macro_use]
pub(crate) mod market;
#[macro_use]
pub(crate) mod models;
#[macro_use]
pub(crate) mod oauth;
#[macro_use]
pub(crate) mod params;
#[macro_use]
pub(crate) mod quota;
#[macro_use]
pub(crate) mod runtimes;
#[macro_use]
pub(crate) mod status;
#[macro_use]
pub(crate) mod verify;

pub(crate) use accounts::{
    create_direct_http_instance, create_provider_instance, delete_provider_instance,
    update_provider_instance,
};
pub(crate) use check::{check_provider_runtime, check_provider_runtimes};
pub(crate) use custom::register_custom_provider_runtime;
pub(crate) use import::{
    apply_account_import, create_gateway_instance, list_account_import_adapters,
    list_gateway_templates, preview_account_import,
};
pub(crate) use instances::{
    list_provider_instances, set_driver_default_instance, set_provider_instance_enabled,
};
pub(crate) use lifecycle::{
    install_acp_market_runtime, uninstall_provider_runtime, upgrade_acp_market_runtime,
};
pub(crate) use market::{
    check_acp_market_updates, get_acp_market_catalog, get_acp_market_registry_source,
    refresh_acp_market_catalog, reset_acp_market_registry_source, set_acp_market_registry_source,
};
pub(crate) use models::{list_provider_models, update_provider_instance_models};
pub(crate) use oauth::start_official_oauth_login;
pub(crate) use params::{
    update_provider_instance_env_vars, update_provider_instance_model_preferences,
    update_provider_instance_runtime_params,
};
pub(crate) use quota::{
    list_account_usage_sources, refresh_account_usage_source, refresh_account_usage_sources,
};
pub(crate) use runtimes::list_provider_runtimes;
pub(crate) use status::list_provider_statuses;
pub(crate) use verify::verify_provider_instance_model;

use asset_core::contracts::{AppError, AppResult as RuntimeAppResult};

pub(super) fn parse_instance_id(
    raw: &str,
) -> RuntimeAppResult<agent_providers::ProviderInstanceId> {
    agent_providers::ProviderInstanceId::parse(raw)
        .map_err(|error| AppError::Validation(error.to_string()))
}

#[cfg(test)]
#[path = "providers_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "market_lifecycle_tests.rs"]
mod market_lifecycle_tests;
