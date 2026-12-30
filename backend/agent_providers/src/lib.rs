#![cfg_attr(test, allow(clippy::disallowed_methods))]
//! Stateful provider control plane for AssetIWeave.
//!
//! `agent_providers` owns the independent `control_plane.sqlite` database (M001),
//! multi-account provider instance lifecycle, runtime discovery/maintenance,
//! offline model manifests, usage aggregation, external account import, and the
//! [`AssetCoreExecutionBridge`] that implements `agent_contracts::AgentExecutionPort`.
//!
//! Dependency boundary: `agent_contracts` is the only seam this crate exposes to
//! the rest of the app, and `plugin_manager` is the single lower-level dependency
//! it is allowed to call down into. That dependency exists solely so every byte
//! that touches the disk — registry fetch/revalidation, artifact download and
//! extraction, package-runner environments, boundary-checked version removal and
//! the enabled-plugin store — is delegated to `plugin_manager` instead of being
//! hand-rolled here (ADR-0017/0020/0024). `agent_providers` never depends on
//! `agent_engine` or `asset_core`.

mod account_import;
mod acp_market;
mod acp_market_catalog;
mod bootstrap;
mod config_fingerprint;
mod coordinator;
mod credentials;
mod db;
mod domain;
mod env_secrets;
mod error;
mod execution_bridge;
mod execution_bridge_support;
mod execution_workspace;
mod gateway_templates;
mod manifest;
mod model_preferences;
mod oauth_login;
mod paths;
mod quota;
mod registry;
mod repository;
mod runtime;
mod service;
mod service_market;
mod service_parameters;
mod session_leases;
mod status;
mod usage_source;

pub use account_import::{
    default_registry, format_import_source, parse_import_source, AccountImportAdapter,
    AccountImportAdapterDescriptor, AccountImportCapabilities, AccountImportDiscovery,
    AccountImportFailure, AccountImportItemStatus, AccountImportPreview, AccountImportPreviewItem,
    AccountImportRegistry, AccountImportReport, AccountImportRoot, AccountImportService,
    AccountImportSourceKind, AccountImportUnreadable, ExternalAccountCandidate,
    ExternalQuotaObservation, ExternalTotpEntry, ParsedImportSource,
};
pub use acp_market::{
    effective_runtime_driver, first_class_driver_for_registry_id, platform_key,
    runtime_driver_for_agent, trusted_icon_url, url_origin_prefix, validate_registry_source,
    AcpCatalogTier, AcpDistributionAvailability, AcpMarketCatalog, AcpMarketEntry,
    AcpMarketService, AcpMarketSourceState, AcpRegistrySource, AcpRegistrySourceOrigin,
    ACP_MARKET_NAMESPACE, ACP_MARKET_SOURCE_ENV, ACP_REGISTRY_SOURCE,
    ACP_REGISTRY_SOURCE_SETTING_KEY, ACP_TRUSTED_ICON_PREFIX, CORE_ENGINE_IDS,
};
pub use bootstrap::{
    bootstrap_control_plane, local_runtime_drivers, ControlPlaneBootstrap, BUILTIN_PROVIDER_DRIVERS,
};
pub use coordinator::{MaintenanceScope, ProviderMaintenanceCoordinator};
pub use credentials::ProviderCredentialStore;
pub use db::open_control_plane_pool;
pub use domain::{
    ProviderInstanceRecord, ProviderQuotaSource, ProviderRuntimeRecord, RuntimeForm, RuntimeSource,
};
pub use error::ProviderServiceError;
pub use execution_bridge::AssetCoreExecutionBridge;
pub use gateway_templates::{
    plan_instance, template, GatewayInstancePlan, GatewayTemplate, GatewayWireApi, QuotaProtocol,
    BUILTIN_TEMPLATES,
};
pub use manifest::ModelManifestStore;
pub use model_preferences::apply_model_preferences;
pub use oauth_login::{
    OAuthLoginHost, OAuthLoginOutcome, OAuthLoginPlan, OAuthLoginRequest,
    DEFAULT_CREDENTIAL_TIMEOUT,
};
pub use paths::{ControlPlanePaths, PathAnchors};
pub use quota::{
    HttpQuotaClient, ProviderUsageAggregate, ProviderUsagePool, ProviderUsagePoolMember,
    UsageAccount, UsageAggregator,
};
pub use registry::ProviderAdapterRegistry;
pub use repository::ProviderRepository;
pub use runtime::{
    runtime_binary_candidates, BinaryArchiveInstall, CustomRuntimeRegistration, InstalledRuntime,
    ManagedRuntimeRequest, PackageRuntimeInstall, ProgressCallback, ProviderProgress,
    RuntimeInstaller, RuntimeProbe, SystemRuntimeProbe,
};
pub use service::{
    apply_manual_plan_label, BatchRefreshItem, DirectHttpInstanceRequest, GatewayInstanceRequest,
    ModelVerificationResult, PreparedModelVerification, ProviderCredentialWrite, ProviderService,
    ProviderServiceOptions,
};
pub use service_parameters::{
    validate_driver_config, EnvVarInput, RuntimeParamsOutcome, RuntimeParamsPatch,
};
pub use session_leases::{SessionLease, SessionLeaseRegistry};
pub use status::ProviderStatusCache;
pub use usage_source::{
    engine_usage_pools, UsageRefreshOutcome, UsageRefreshReport, UsageSource, UsageWindow,
    DEFAULT_USAGE_REFRESH_COOLDOWN_MINS,
};

// Convenience re-exports of shared contract and plugin types used by provider
// control-plane callers in desktop/CLI hosts.
pub use agent_contracts::{
    ConnectivityStatus, DriverKind, ExecutionCancellation, ExecutionRouteTarget, InferenceWireApi,
    InstanceModelPreferences, ModelDescriptor, ModelPreference, ModelVerificationRecord,
    PortablePath, ProbeSessionReceipt, ProbeSessionSink, ProviderEnvVar, ProviderHealthState,
    ProviderInstanceConfig, ProviderInstanceId, ProviderStatusSnapshot, QuotaMode, RefreshPolicy,
    StorageLayout, UsageBalance, UsageRefreshTrigger,
};
pub use plugin_manager::{HostPlatform, PackageRunnerKind, RunnerHost, UpdateStatus};

#[cfg(test)]
#[allow(dead_code)]
mod test_support;
