use std::{fmt, path::PathBuf, sync::Arc};

use agent_contracts::{
    DriverKind, ManagedConversationStream, ManagedConversationStreamPort, PortablePath,
    ProbeSessionReceipt, ProbeSessionSink, ProviderAdapter, ProviderInstanceConfig,
    ProviderInstanceId, StorageLayout,
};
use plugin_manager::{ArtifactInstaller, RegistryCache, RegistryClient, RunnerHost};

use crate::{
    acp_market::{AcpMarketCatalog, AcpMarketService, ACP_REGISTRY_SOURCE},
    coordinator::ProviderMaintenanceCoordinator,
    credentials::ProviderCredentialStore,
    db::open_control_plane_pool,
    domain::ProviderRuntimeRecord,
    error::ProviderServiceError,
    manifest::ModelManifestStore,
    paths::{ControlPlanePaths, PathAnchors},
    quota::{HttpQuotaClient, UsageAggregator},
    registry::ProviderAdapterRegistry,
    repository::ProviderRepository,
    runtime::{RuntimeInstaller, RuntimeProbe, SystemRuntimeProbe},
    session_leases::SessionLeaseRegistry,
    status::ProviderStatusCache,
};

/// Raw credential bytes accepted by instance create/update. Debug output is redacted.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ProviderCredentialWrite {
    bytes: Vec<u8>,
}

impl ProviderCredentialWrite {
    pub fn new(bytes: impl Into<Vec<u8>>) -> Self {
        Self {
            bytes: bytes.into(),
        }
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }
}

impl fmt::Debug for ProviderCredentialWrite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProviderCredentialWrite")
            .field("bytes", &format!("<{} bytes redacted>", self.bytes.len()))
            .finish()
    }
}

/// Construction options, with test-sandbox overrides for every external seam.
#[derive(Default)]
pub struct ProviderServiceOptions {
    pub paths: Option<ControlPlanePaths>,
    pub anchors: Option<PathAnchors>,
    pub runtime_probe: Option<Arc<dyn RuntimeProbe>>,
    /// Overrides the artifact installer (defaults to a byte-capped HTTP client).
    pub artifact_installer: Option<Arc<ArtifactInstaller>>,
    /// Overrides the host `npx` / `uvx` search path (defaults to process `PATH`).
    pub runner_host: Option<RunnerHost>,
    pub manifest_cache_path: Option<PathBuf>,
    /// Narrow port back into the main database for `IsolatedData` account instances.
    ///
    /// `agent_providers` must never link `asset_core`, so the composition root injects the
    /// implementation here. Leaving it `None` disables managed-stream synchronisation
    /// entirely (and logs a warning), which is what a process with no main database to write
    /// to wants.
    pub managed_stream_port: Option<Arc<dyn ManagedConversationStreamPort>>,
    /// Optional observer notified whenever probing or manual verification creates a native session.
    pub probe_session_sink: Option<Arc<dyn ProbeSessionSink>>,
}

impl fmt::Debug for ProviderServiceOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProviderServiceOptions")
            .field("paths", &self.paths)
            .field("anchors", &self.anchors)
            .field("manifest_cache_path", &self.manifest_cache_path)
            .field(
                "managed_stream_port",
                &self.managed_stream_port.as_ref().map(|_| "<injected>"),
            )
            .field(
                "probe_session_sink",
                &self.probe_session_sink.as_ref().map(|_| "<injected>"),
            )
            .finish()
    }
}

/// Single business facade for the provider control plane.
#[derive(Clone)]
pub struct ProviderService {
    pub(crate) repository: ProviderRepository,
    pub(crate) registry: ProviderAdapterRegistry,
    pub(crate) credentials: ProviderCredentialStore,
    pub(crate) paths: ControlPlanePaths,
    pub(crate) anchors: PathAnchors,
    pub(crate) manifest: Arc<ModelManifestStore>,
    coordinator: Arc<ProviderMaintenanceCoordinator>,
    runtime_probe: Arc<dyn RuntimeProbe>,
    runtime_installer: RuntimeInstaller,
    pub(crate) status_cache: ProviderStatusCache,
    http_quota: HttpQuotaClient,
    usage_aggregator: UsageAggregator,
    /// Live-session leases that block a managed-runtime uninstall.
    session_leases: SessionLeaseRegistry,
    managed_stream_port: Option<Arc<dyn ManagedConversationStreamPort>>,
    probe_session_sink: Option<Arc<dyn ProbeSessionSink>>,
}

impl fmt::Debug for ProviderService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProviderService")
            .field("paths", &self.paths)
            .field("drivers", &self.registry.drivers())
            .finish()
    }
}

impl ProviderService {
    /// Opens the control-plane database (running every migration) and builds the service.
    pub async fn open(options: ProviderServiceOptions) -> Result<Self, ProviderServiceError> {
        let paths = options.paths.unwrap_or_else(ControlPlanePaths::from_env);
        let anchors = options.anchors.unwrap_or_else(PathAnchors::current);
        let pool = open_control_plane_pool(&paths.database_path).await?;
        let repository = ProviderRepository::new(pool);
        let credentials = ProviderCredentialStore::new(paths.credentials_dir.clone());
        let manifest_cache = options
            .manifest_cache_path
            .unwrap_or_else(|| paths.model_manifest_cache_path.clone());
        let manifest = Arc::new(ModelManifestStore::new(Some(&manifest_cache)));
        let registry = ProviderAdapterRegistry::new();
        let status_cache =
            ProviderStatusCache::new(repository.clone(), registry.clone(), Arc::clone(&manifest));
        let artifact_installer = match options.artifact_installer {
            Some(installer) => installer,
            None => Arc::new(ArtifactInstaller::with_defaults()?),
        };
        let runner_host = options.runner_host.unwrap_or_else(RunnerHost::from_env);

        Ok(Self {
            repository,
            registry,
            credentials,
            paths,
            anchors,
            manifest,
            coordinator: Arc::new(ProviderMaintenanceCoordinator::new()),
            runtime_probe: options
                .runtime_probe
                .unwrap_or_else(|| Arc::new(SystemRuntimeProbe)),
            runtime_installer: RuntimeInstaller::new(artifact_installer, runner_host),
            status_cache,
            http_quota: HttpQuotaClient::new(),
            usage_aggregator: UsageAggregator,
            session_leases: SessionLeaseRegistry::new(),
            managed_stream_port: options.managed_stream_port,
            probe_session_sink: options.probe_session_sink,
        })
    }

    /// Emits a structured probe/verification session receipt to the configured sink, if any.
    pub(crate) fn emit_probe_session(&self, receipt: ProbeSessionReceipt) {
        if let Some(sink) = self.probe_session_sink.as_ref() {
            sink.on_probe_session(receipt);
        }
    }

    /// Computes the deterministic connection-config fingerprint for `config`, including stored
    /// `0600` sensitive env vars and auth credential bytes.
    pub(crate) fn instance_config_fingerprint(&self, config: &ProviderInstanceConfig) -> String {
        let env_secrets_raw = self
            .credentials
            .read_env_secrets(&config.instance_id)
            .ok()
            .flatten();
        let credential_blob = self.credentials.read(&config.instance_id).ok().flatten();
        crate::config_fingerprint::compute_config_fingerprint(
            config,
            env_secrets_raw.as_deref(),
            credential_blob.as_deref(),
        )
    }

    /// Registry of live provider sessions, shared with the execution bridge.
    pub(crate) fn session_leases(&self) -> &SessionLeaseRegistry {
        &self.session_leases
    }

    /// Number of active one-shot or persistent sessions currently holding a lease
    /// on `driver` (used for preflight checks before uninstalling a runtime).
    pub fn active_session_count(&self, driver: &DriverKind) -> usize {
        self.session_leases.count(driver.as_str())
    }

    /// Acquires an RAII live-session lease for `driver`. Primarily exposed for
    /// host integration tests verifying active-lease uninstall rejection.
    pub fn acquire_session_lease(&self, driver: &DriverKind) -> crate::SessionLease {
        self.session_leases.acquire(driver.as_str())
    }

    // ---- accessors ------------------------------------------------------

    pub(crate) fn repository(&self) -> &ProviderRepository {
        &self.repository
    }

    pub fn registry(&self) -> &ProviderAdapterRegistry {
        &self.registry
    }

    pub fn register_adapter(&self, adapter: Arc<dyn ProviderAdapter>) {
        self.registry.register(adapter);
    }

    pub fn paths(&self) -> &ControlPlanePaths {
        &self.paths
    }

    pub fn anchors(&self) -> &PathAnchors {
        &self.anchors
    }

    pub fn credential_store(&self) -> &ProviderCredentialStore {
        &self.credentials
    }

    pub fn manifest(&self) -> &Arc<ModelManifestStore> {
        &self.manifest
    }

    // ---- runtimes -------------------------------------------------------

    pub async fn list_runtimes(&self) -> Result<Vec<ProviderRuntimeRecord>, ProviderServiceError> {
        self.repository.list_runtimes().await
    }

    pub async fn runtime_for(
        &self,
        driver: &DriverKind,
    ) -> Result<Option<ProviderRuntimeRecord>, ProviderServiceError> {
        self.repository.get_runtime(driver).await
    }

    pub async fn count_enabled_instances_for_driver(
        &self,
        driver: &DriverKind,
    ) -> Result<u64, ProviderServiceError> {
        self.repository
            .count_enabled_instances_for_driver(driver)
            .await
    }

    // ---- ACP marketplace (read path) -----------------------------------

    /// Fetches (ETag revalidated, with offline fallback) and synthesizes the
    /// read-only ACP marketplace catalog for `source`.
    pub async fn acp_market_catalog(
        &self,
        source: &str,
    ) -> Result<AcpMarketCatalog, ProviderServiceError> {
        let client = RegistryClient::new(RegistryCache::at_home(&self.paths.home_dir))?;
        AcpMarketService::new(client, self.repository.clone())
            .catalog(source)
            .await
    }

    /// Reads the cached ACP marketplace snapshot for `source` without making any
    /// network request, falling back to the curated builtin snapshot on cold start.
    pub async fn acp_market_catalog_passive(
        &self,
        source: &str,
    ) -> Result<AcpMarketCatalog, ProviderServiceError> {
        let client = RegistryClient::new(RegistryCache::at_home(&self.paths.home_dir))?;
        AcpMarketService::new(client, self.repository.clone())
            .catalog_passive(source)
            .await
    }

    /// Reads the cached ACP marketplace snapshot for `source` without any network call.
    pub async fn acp_market_catalog_offline(
        &self,
        source: &str,
    ) -> Result<AcpMarketCatalog, ProviderServiceError> {
        let client = RegistryClient::new(RegistryCache::at_home(&self.paths.home_dir))?;
        AcpMarketService::new(client, self.repository.clone())
            .catalog_offline(source)
            .await
    }

    /// Convenience wrapper using the default [`ACP_REGISTRY_SOURCE`].
    pub async fn acp_market(&self) -> Result<AcpMarketCatalog, ProviderServiceError> {
        self.acp_market_catalog(ACP_REGISTRY_SOURCE).await
    }

    // ---- managed conversation streams (narrow port) ----------------------

    /// True when the composition root injected a managed conversation-stream port.
    ///
    /// Without it an [`StorageLayout::IsolatedData`] write silently skips its internal stream
    /// registration, so a host that reports "registered" must be able to ask this first.
    ///
    /// [`StorageLayout::IsolatedData`]: agent_contracts::StorageLayout::IsolatedData
    pub fn has_managed_stream_port(&self) -> bool {
        self.managed_stream_port.is_some()
    }

    /// Portable-path anchor of the managed data root one instance owns.
    ///
    /// An explicit `isolated_dir` wins; otherwise the driver-side default
    /// `@local-data/provider-accounts/<driver>/<instance_id>/data` is used, which is the same
    /// anchor every engine driver materializes.
    fn managed_data_anchor(config: &ProviderInstanceConfig) -> Option<String> {
        if let Some(isolated) = config.isolated_dir.as_ref() {
            return Some(isolated.as_str().to_string());
        }
        PortablePath::parse(format!(
            "@local-data/provider-accounts/{}/{}/data",
            config.driver.as_str(),
            config.instance_id.as_str()
        ))
        .ok()
        .map(|path| path.as_str().to_string())
    }

    /// Idempotently registers the internal conversation stream of an
    /// [`StorageLayout::IsolatedData`] instance.
    ///
    /// Synchronisation is best-effort on purpose: the instance row is the source of truth and
    /// every later write re-runs this, so a port failure must not make an otherwise valid
    /// create or update fail. It is always logged.
    pub(super) async fn sync_managed_stream(&self, config: &ProviderInstanceConfig) {
        if config.storage_layout != StorageLayout::IsolatedData {
            return;
        }
        let Some(port) = self.managed_stream_port.as_deref() else {
            tracing::warn!(
                action = "providers.managed_stream.port_missing",
                instance_id = %config.instance_id,
                "no managed conversation-stream port is injected; skipping stream registration"
            );
            return;
        };
        let Some(location) = Self::managed_data_anchor(config) else {
            return;
        };
        let stream = ManagedConversationStream {
            instance_id: config.instance_id.clone(),
            driver: config.driver.as_str().to_string(),
            location,
            display_name: config.display_name.clone(),
        };
        if let Err(error) = port.register_managed_stream(stream).await {
            tracing::warn!(
                action = "providers.managed_stream.register_failed",
                instance_id = %config.instance_id,
                error = %error,
                "could not register the managed conversation stream"
            );
        }
    }

    /// Idempotently removes the internal conversation stream of a deleted instance.
    pub(super) async fn unsync_managed_stream(&self, instance_id: &ProviderInstanceId) {
        let Some(port) = self.managed_stream_port.as_deref() else {
            return;
        };
        if let Err(error) = port.unregister_managed_stream(instance_id).await {
            tracing::warn!(
                action = "providers.managed_stream.unregister_failed",
                instance_id = %instance_id,
                error = %error,
                "could not remove the managed conversation stream"
            );
        }
    }

    /// Builds the `AgentExecutionPort` bridge used by `asset_core`.
    pub fn execution_bridge(
        self: &Arc<Self>,
    ) -> Arc<crate::execution_bridge::AssetCoreExecutionBridge> {
        Arc::new(crate::execution_bridge::AssetCoreExecutionBridge::new(
            Arc::clone(self),
        ))
    }
}

// Instance lifecycle, status, quota and import live in sibling files but stay child modules of
// `service` so they can reach the private service state.
#[path = "service_accounts.rs"]
mod service_accounts;
#[path = "service_defaults.rs"]
mod service_defaults;
#[path = "service_direct_http.rs"]
mod service_direct_http;
#[path = "service_import.rs"]
mod service_import;

pub use service_defaults::apply_manual_plan_label;
pub(crate) use service_defaults::{apply_imported_plan_label, normalize_plan_label};
pub use service_direct_http::DirectHttpInstanceRequest;
pub use service_import::GatewayInstanceRequest;
#[path = "service_status.rs"]
mod service_status;
#[path = "service_usage.rs"]
mod service_usage;
#[path = "service_verify.rs"]
mod service_verify;

pub use service_status::BatchRefreshItem;
pub use service_verify::{ModelVerificationResult, PreparedModelVerification};

// Runtime lifecycle (discover/install/upgrade/uninstall) lives in a sibling file
// but stays a child module of `service` so it can reach the private service state.
#[path = "runtime_lifecycle.rs"]
mod runtime_lifecycle;

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "managed_runtime_tests.rs"]
mod runtime_lifecycle_tests;

#[cfg(test)]
#[path = "service_accounts_tests.rs"]
mod service_accounts_tests;
