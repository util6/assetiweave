//! Stateful provider control plane for AssetIWeave.
//!
//! `agent_providers` owns the independent `control_plane.sqlite` database (M001),
//! multi-account provider instance lifecycle, runtime discovery/maintenance,
//! offline model manifests, usage aggregation, Cockpit Tools import, and the
//! [`AssetCoreExecutionBridge`] that implements `agent_contracts::AgentExecutionPort`.
//!
//! The crate depends only on `agent_contracts` for provider-facing seams; it never
//! depends on `agent_engine` or `asset_core`.

pub mod acp_market;
pub mod cockpit;
pub mod coordinator;
pub mod credentials;
pub mod db;
pub mod domain;
pub mod error;
pub mod execution_bridge;
mod execution_bridge_support;
mod execution_workspace;
pub mod manifest;
pub mod paths;
pub mod quota;
pub mod registry;
pub mod repository;
pub mod runtime;
pub mod service;
pub mod status;

pub use acp_market::{
    first_class_driver_for_registry_id, platform_key, runtime_driver_for_agent,
    AcpDistributionAvailability, AcpDistributionKind, AcpMarketCatalog, AcpMarketEntry,
    AcpMarketService, AcpMarketSourceState, ACP_MARKET_NAMESPACE, ACP_REGISTRY_SOURCE,
};
pub use cockpit::{
    CockpitAccountCandidate, CockpitImportItemStatus, CockpitImportPaths, CockpitImportPreview,
    CockpitImportPreviewItem, CockpitImportReport, CockpitImporter,
};
pub use coordinator::{MaintenanceScope, ProviderMaintenanceCoordinator};
pub use credentials::ProviderCredentialStore;
pub use db::open_control_plane_pool;
pub use domain::{
    ProviderInstanceRecord, ProviderQuotaSource, ProviderRuntimeRecord, RuntimeForm, RuntimeSource,
};
pub use error::ProviderServiceError;
pub use execution_bridge::AssetCoreExecutionBridge;
pub use manifest::ModelManifestStore;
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
pub use service::{ProviderCredentialWrite, ProviderService, ProviderServiceOptions};
pub use status::ProviderStatusCache;

#[cfg(test)]
pub mod test_support;
