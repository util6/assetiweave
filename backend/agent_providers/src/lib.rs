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

pub mod account_import;
pub mod acp_market;
mod acp_market_catalog;
pub mod bootstrap;
pub mod config_fingerprint;
pub mod coordinator;
pub mod credentials;
pub mod db;
pub mod domain;
pub mod env_secrets;
pub mod error;
pub mod execution_bridge;
mod execution_bridge_support;
mod execution_workspace;
pub mod gateway_templates;
pub mod manifest;
pub mod model_preferences;
pub mod oauth_login;
pub mod paths;
pub mod quota;
pub mod registry;
pub mod repository;
pub mod runtime;
pub mod service;
mod service_market;
pub mod service_parameters;
pub mod session_leases;
pub mod status;
pub mod usage_source;

pub use account_import::{
    default_registry, format_import_source, parse_import_source, AccountImportAdapter,
    AccountImportAdapterDescriptor, AccountImportCapabilities, AccountImportDiscovery,
    AccountImportFailure, AccountImportItemStatus, AccountImportPreview, AccountImportPreviewItem,
    AccountImportRegistry, AccountImportReport, AccountImportRoot, AccountImportService,
    AccountImportSourceKind, AccountImportUnreadable, ExternalAccountCandidate,
    ExternalQuotaObservation, ExternalTotpEntry, ParsedImportSource,
};
pub use acp_market::{
    first_class_driver_for_registry_id, platform_key, runtime_driver_for_agent, trusted_icon_url,
    validate_registry_source, AcpCatalogTier, AcpDistributionAvailability, AcpMarketCatalog,
    AcpMarketEntry, AcpMarketService, AcpMarketSourceState, AcpRegistrySource,
    AcpRegistrySourceOrigin, ACP_MARKET_NAMESPACE, ACP_MARKET_SOURCE_ENV, ACP_REGISTRY_SOURCE,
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
    BinaryArchiveInstall, CustomRuntimeRegistration, InstalledRuntime, ManagedRuntimeRequest,
    PackageRuntimeInstall, ProviderProgress, RuntimeInstaller, RuntimeProbe, SystemRuntimeProbe,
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

// Contract types re-exported through the crate's single documented seam so the
// desktop command surface can project status/model/instance data without taking
// a direct `agent_contracts` dependency of its own.
pub use agent_contracts::{
    ConnectivityStatus, DriverKind, ExecutionCancellation, ExecutionRouteTarget, InferenceWireApi,
    InstanceModelPreferences, ModelDescriptor, ModelPreference, ModelVerificationRecord,
    PortablePath, ProbeSessionReceipt, ProbeSessionSink, ProviderEnvVar, ProviderHealthState,
    ProviderInstanceConfig, ProviderInstanceId, ProviderStatusSnapshot, QuotaMode, RefreshPolicy,
    StorageLayout, UsageBalance, UsageRefreshTrigger,
};
pub use plugin_manager::{HostPlatform, PackageRunnerKind, RunnerHost, UpdateStatus};

#[cfg(test)]
pub mod test_support;
