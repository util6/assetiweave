use std::{collections::HashMap, fmt, path::PathBuf, sync::Arc};

use agent_contracts::{
    DriverKind, ModelDescriptor, PortablePath, ProviderAdapter, ProviderAuthStatus, ProviderEnvVar,
    ProviderHealthState, ProviderInstanceConfig, ProviderInstanceId, ProviderStatusSnapshot,
};
use chrono::Utc;
use plugin_manager::{ArtifactInstaller, RegistryCache, RegistryClient, RunnerHost};

use crate::{
    acp_market::{
        effective_runtime_driver, AcpMarketCatalog, AcpMarketService, ACP_REGISTRY_SOURCE,
    },
    cockpit::{CockpitImportPaths, CockpitImportPreview, CockpitImportReport, CockpitImporter},
    coordinator::{MaintenanceScope, ProviderMaintenanceCoordinator},
    credentials::ProviderCredentialStore,
    db::open_control_plane_pool,
    domain::{ProviderInstanceRecord, ProviderQuotaSource, ProviderRuntimeRecord},
    error::ProviderServiceError,
    manifest::ModelManifestStore,
    paths::{ControlPlanePaths, PathAnchors},
    quota::{HttpQuotaClient, ProviderUsageAggregate, UsageAccount, UsageAggregator},
    registry::ProviderAdapterRegistry,
    repository::ProviderRepository,
    runtime::{ProgressCallback, RuntimeInstaller, RuntimeProbe, SystemRuntimeProbe},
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
}

impl fmt::Debug for ProviderServiceOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProviderServiceOptions")
            .field("paths", &self.paths)
            .field("anchors", &self.anchors)
            .field("manifest_cache_path", &self.manifest_cache_path)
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
    /// Opens the control-plane database (running M001) and builds the service.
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
        })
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

    // ---- instances ------------------------------------------------------

    pub async fn list_instances(
        &self,
    ) -> Result<Vec<ProviderInstanceRecord>, ProviderServiceError> {
        self.repository.list_instances().await
    }

    pub async fn get_instance(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<ProviderInstanceRecord, ProviderServiceError> {
        self.repository
            .get_instance(instance_id)
            .await?
            .ok_or_else(|| ProviderServiceError::NotFound {
                entity: "provider instance",
                id: instance_id.to_string(),
            })
    }

    pub async fn create_instance(
        &self,
        mut config: ProviderInstanceConfig,
        credential: Option<ProviderCredentialWrite>,
    ) -> Result<ProviderInstanceRecord, ProviderServiceError> {
        config.validate()?;
        if self
            .repository
            .get_instance(&config.instance_id)
            .await?
            .is_some()
        {
            return Err(ProviderServiceError::AlreadyExists {
                entity: "provider instance",
                id: config.instance_id.to_string(),
            });
        }

        let previous = self.credentials.read(&config.instance_id)?;
        let wrote_credential = if let Some(credential) = credential {
            config.credential_ref = Some(
                self.credentials
                    .write(&config.instance_id, credential.as_bytes())?,
            );
            true
        } else {
            false
        };

        let record = ProviderInstanceRecord::new(config, Utc::now());
        match self.repository.insert_instance(&record).await {
            Ok(()) => Ok(record),
            Err(error) => {
                if wrote_credential {
                    let _ = self
                        .credentials
                        .restore(&record.config.instance_id, previous.as_deref());
                }
                Err(error)
            }
        }
    }

    pub async fn update_instance(
        &self,
        config: ProviderInstanceConfig,
        credential: Option<ProviderCredentialWrite>,
    ) -> Result<ProviderInstanceRecord, ProviderServiceError> {
        self.update_instance_internal(config, credential, true)
            .await
    }

    async fn update_instance_internal(
        &self,
        mut config: ProviderInstanceConfig,
        credential: Option<ProviderCredentialWrite>,
        preserve_existing_credential_ref: bool,
    ) -> Result<ProviderInstanceRecord, ProviderServiceError> {
        config.validate()?;
        let existing = self
            .repository
            .get_instance(&config.instance_id)
            .await?
            .ok_or_else(|| ProviderServiceError::NotFound {
                entity: "provider instance",
                id: config.instance_id.to_string(),
            })?;

        let previous = if credential.is_some() {
            self.credentials.read(&config.instance_id)?
        } else {
            None
        };
        let wrote_credential = if let Some(credential) = credential {
            config.credential_ref = Some(
                self.credentials
                    .write(&config.instance_id, credential.as_bytes())?,
            );
            true
        } else {
            if preserve_existing_credential_ref {
                config.credential_ref = existing.config.credential_ref.clone();
            }
            false
        };

        let record = ProviderInstanceRecord {
            config,
            created_at: existing.created_at,
            updated_at: Utc::now(),
        };
        match self.repository.update_instance(&record).await {
            Ok(true) => Ok(record),
            Ok(false) => {
                if wrote_credential {
                    let _ = self
                        .credentials
                        .restore(&record.config.instance_id, previous.as_deref());
                }
                Err(ProviderServiceError::NotFound {
                    entity: "provider instance",
                    id: record.config.instance_id.to_string(),
                })
            }
            Err(error) => {
                if wrote_credential {
                    let _ = self
                        .credentials
                        .restore(&record.config.instance_id, previous.as_deref());
                }
                Err(error)
            }
        }
    }

    pub async fn delete_instance(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<(), ProviderServiceError> {
        self.repository
            .get_instance(instance_id)
            .await?
            .ok_or_else(|| ProviderServiceError::NotFound {
                entity: "provider instance",
                id: instance_id.to_string(),
            })?;
        let previous = self.credentials.read(instance_id)?;
        let removed_credential = self.credentials.delete(instance_id)?;

        match self.repository.delete_instance(instance_id).await {
            Ok(true) => {
                // The env-secret blob is a sibling file and is not covered by the
                // credential rollback above; drop it only after the row is gone.
                let _ = self.credentials.delete_env_secrets(instance_id);
                Ok(())
            }
            Ok(false) => {
                if removed_credential {
                    let _ = self.credentials.restore(instance_id, previous.as_deref());
                }
                Err(ProviderServiceError::NotFound {
                    entity: "provider instance",
                    id: instance_id.to_string(),
                })
            }
            Err(error) => {
                if removed_credential {
                    let _ = self.credentials.restore(instance_id, previous.as_deref());
                }
                Err(error)
            }
        }
    }

    pub async fn set_instance_enabled(
        &self,
        instance_id: &ProviderInstanceId,
        enabled: bool,
    ) -> Result<ProviderInstanceRecord, ProviderServiceError> {
        let existing = self.get_instance(instance_id).await?;
        let mut config = existing.config;
        config.enabled = enabled;
        let record = self.update_instance(config, None).await?;
        self.rehydrate_status(&record).await?;
        Ok(record)
    }

    /// Replaces the instance's custom model supplements while preserving discovered
    /// and bundled-manifest models. Custom supplements are persisted in the cached
    /// status snapshot so the workspace renders them immediately after save, without
    /// spawning any probe subprocess.
    pub async fn update_instance_custom_models(
        &self,
        instance_id: &ProviderInstanceId,
        custom_models: Vec<ModelDescriptor>,
    ) -> Result<ProviderStatusSnapshot, ProviderServiceError> {
        let mut snapshot = self.status_snapshot(instance_id).await?;
        let mut merged: Vec<ModelDescriptor> = snapshot
            .models
            .iter()
            .filter(|model| !model.is_custom)
            .cloned()
            .collect();
        for mut model in custom_models {
            if model.slug.trim().is_empty() {
                continue;
            }
            if merged.iter().any(|existing| existing.slug == model.slug) {
                continue;
            }
            model.is_custom = true;
            merged.push(model);
        }
        snapshot.models = merged;
        self.status_cache.store(&snapshot).await?;
        Ok(snapshot)
    }

    /// Clears credentials and marks the instance unauthenticated without deleting it.
    ///
    /// Only the *auth* credential file is removed. Sensitive environment variables
    /// live in a separate `<instance>.env.json` blob and intentionally survive a
    /// sign-out: runtime configuration is not an authentication artefact. Deleting
    /// the instance removes both.
    pub async fn sign_out_instance(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<ProviderInstanceRecord, ProviderServiceError> {
        let existing = self.get_instance(instance_id).await?;
        let previous = self.credentials.read(instance_id)?;
        self.credentials.delete(instance_id)?;
        let mut config = existing.config;
        config.credential_ref = None;
        let record = match self.update_instance_internal(config, None, false).await {
            Ok(record) => record,
            Err(error) => {
                let _ = self.credentials.restore(instance_id, previous.as_deref());
                return Err(error);
            }
        };

        let runtime = self
            .repository
            .get_runtime(&effective_runtime_driver(&record.config))
            .await?;
        let mut snapshot = self
            .status_cache
            .fallback_snapshot(&record, runtime.as_ref());
        snapshot.auth_status = ProviderAuthStatus::Unauthenticated;
        snapshot.usage_limits = None;
        snapshot.state = if record.config.enabled {
            ProviderHealthState::Warning
        } else {
            ProviderHealthState::Disabled
        };
        snapshot.checked_at = Utc::now();
        self.status_cache.store(&snapshot).await?;
        Ok(record)
    }

    // ---- status ---------------------------------------------------------

    pub async fn cached_status(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<Option<ProviderStatusSnapshot>, ProviderServiceError> {
        self.repository.get_status(instance_id).await
    }

    pub async fn status_snapshot(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<ProviderStatusSnapshot, ProviderServiceError> {
        let record = self.get_instance(instance_id).await?;
        let runtime = self
            .repository
            .get_runtime(&effective_runtime_driver(&record.config))
            .await?;
        let cached = self.repository.get_status(instance_id).await?;
        Ok(self
            .status_cache
            .hydrate(&record, runtime.as_ref(), cached.as_ref()))
    }

    pub async fn list_status_snapshots(
        &self,
    ) -> Result<Vec<ProviderStatusSnapshot>, ProviderServiceError> {
        let instances = self.repository.list_instances().await?;
        let statuses: HashMap<_, _> = self
            .repository
            .list_statuses()
            .await?
            .into_iter()
            .map(|snapshot| (snapshot.instance_id.clone(), snapshot))
            .collect();
        let mut snapshots = Vec::with_capacity(instances.len());
        for record in &instances {
            let runtime = self
                .repository
                .get_runtime(&effective_runtime_driver(&record.config))
                .await?;
            snapshots.push(self.status_cache.hydrate(
                record,
                runtime.as_ref(),
                statuses.get(record.instance_id()),
            ));
        }
        Ok(snapshots)
    }

    async fn resolve_effective_instance(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<
        (
            ProviderInstanceRecord,
            Option<ProviderRuntimeRecord>,
            ProviderInstanceRecord,
        ),
        ProviderServiceError,
    > {
        let record = self.get_instance(instance_id).await?;
        let runtime = self
            .repository
            .get_runtime(&effective_runtime_driver(&record.config))
            .await?;
        let effective = self.attach_runtime_binary(&record, runtime.as_ref())?;
        Ok((record, runtime, effective))
    }

    /// Runs a passive probe (must not start an interactive session) and caches it.
    pub async fn probe_passive(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<ProviderStatusSnapshot, ProviderServiceError> {
        let (_record, runtime, effective) = self.resolve_effective_instance(instance_id).await?;
        self.status_cache
            .probe(
                &effective,
                runtime.as_ref(),
                agent_contracts::ProbeMode::Passive,
            )
            .await
    }

    /// Runs an active handshake probe (`ProbeMode::ActiveRefresh`) without
    /// replacing custom model supplements, and caches the result.
    pub async fn probe_active(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<ProviderStatusSnapshot, ProviderServiceError> {
        let (_record, runtime, effective) = self.resolve_effective_instance(instance_id).await?;
        self.status_cache
            .probe(
                &effective,
                runtime.as_ref(),
                agent_contracts::ProbeMode::ActiveRefresh,
            )
            .await
    }

    /// Runs the lightweight, **zero-session** `initialize` handshake and caches the confirmed
    /// capability snapshot.
    ///
    /// This is what a marketplace install or a custom ACP registration calls to light up the
    /// capability matrix without creating a session in the agent's own history.
    pub async fn handshake_capabilities(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<ProviderStatusSnapshot, ProviderServiceError> {
        let (_record, runtime, effective) = self.resolve_effective_instance(instance_id).await?;
        self.status_cache
            .handshake(&effective, runtime.as_ref())
            .await
    }

    /// Explicit refresh. Duplicate clicks coalesce to the cached snapshot while a
    /// probe is already in flight.
    pub async fn refresh_status(
        &self,
        instance_id: &ProviderInstanceId,
        progress: Option<ProgressCallback>,
    ) -> Result<ProviderStatusSnapshot, ProviderServiceError> {
        let (_record, runtime, effective) = self.resolve_effective_instance(instance_id).await?;
        let scope = MaintenanceScope::instance(instance_id.as_str());
        let result = self
            .coordinator
            .try_run_exclusive(&scope, || async {
                self.status_cache
                    .refresh(&effective, runtime.as_ref(), progress.as_ref())
                    .await
            })
            .await;
        match result {
            Err(ProviderServiceError::MaintenanceBusy { .. }) => {
                self.coordinator
                    .run_serialized(&scope, || async { self.status_snapshot(instance_id).await })
                    .await
            }
            other => other,
        }
    }

    /// Resolves the runtime-bound ephemeral instance config without mutating the
    /// persisted `provider_instances` row.
    pub(crate) async fn effective_instance_config(
        &self,
        record: &ProviderInstanceRecord,
    ) -> Result<ProviderInstanceConfig, ProviderServiceError> {
        let runtime = self
            .repository
            .get_runtime(&effective_runtime_driver(&record.config))
            .await?;
        Ok(self.attach_runtime_binary(record, runtime.as_ref())?.config)
    }

    /// Resolves the runtime-bound config and injects decrypted sensitive env values.
    ///
    /// This is the only path that hands [`ProviderInstanceConfig`] to the engine, so
    /// keeping both hydration steps here guarantees probes, refreshes and live turns
    /// all see the same effective configuration.
    fn attach_runtime_binary(
        &self,
        instance: &ProviderInstanceRecord,
        runtime: Option<&ProviderRuntimeRecord>,
    ) -> Result<ProviderInstanceRecord, ProviderServiceError> {
        let mut effective = instance.clone();
        if !matches!(
            effective.config.driver,
            DriverKind::GenericAcp | DriverKind::Custom(_)
        ) || effective.config.binary_override_path.is_some()
        {
            self.inject_sensitive_env(&mut effective.config)?;
            return Ok(effective);
        }
        let Some(runtime) = runtime else {
            self.inject_sensitive_env(&mut effective.config)?;
            return Ok(effective);
        };
        if let Some(raw_binary) = runtime
            .binary_path
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            let expanded = self.anchors.expand(raw_binary);
            if let Ok(path) = PortablePath::parse(expanded.to_string_lossy().as_ref()) {
                effective.config.binary_override_path = Some(path);
            }
        }
        if effective.config.launch_args.is_empty() && !runtime.launch_args.is_empty() {
            effective.config.launch_args = runtime.launch_args.clone();
        }
        // Distribution environment declared by the ledger (for example a market package's
        // runner prefixes) is merged below the instance's own overrides: a user-declared
        // value for the same name always wins.
        for (name, value) in &runtime.env {
            if effective
                .config
                .env_overrides
                .iter()
                .any(|variable| variable.name.eq_ignore_ascii_case(name))
            {
                continue;
            }
            effective.config.env_overrides.push(ProviderEnvVar {
                name: name.clone(),
                value: value.clone(),
                sensitive: false,
                secret_ref: None,
            });
        }
        self.inject_sensitive_env(&mut effective.config)?;
        Ok(effective)
    }

    pub async fn refresh_all_statuses(
        &self,
        progress: Option<ProgressCallback>,
    ) -> Result<Vec<ProviderStatusSnapshot>, ProviderServiceError> {
        let instances = self.repository.list_instances().await?;
        let total = instances.len() as u64;
        let mut snapshots = Vec::with_capacity(instances.len());
        for (index, record) in instances.iter().enumerate() {
            if let Some(progress) = progress.as_ref() {
                progress(crate::runtime::ProviderProgress {
                    phase: "provider".to_string(),
                    completed: index as u64,
                    total: Some(total),
                    message: Some(record.config.instance_id.to_string()),
                });
            }
            snapshots.push(
                self.refresh_status(&record.config.instance_id, progress.clone())
                    .await?,
            );
        }
        if let Some(progress) = progress.as_ref() {
            progress(crate::runtime::ProviderProgress {
                phase: "settled".to_string(),
                completed: total,
                total: Some(total),
                message: None,
            });
        }
        Ok(snapshots)
    }

    async fn rehydrate_status(
        &self,
        record: &ProviderInstanceRecord,
    ) -> Result<(), ProviderServiceError> {
        let runtime = self
            .repository
            .get_runtime(&effective_runtime_driver(&record.config))
            .await?;
        let cached = self.repository.get_status(record.instance_id()).await?;
        let snapshot = self
            .status_cache
            .hydrate(record, runtime.as_ref(), cached.as_ref());
        self.status_cache.store(&snapshot).await
    }

    // ---- quota ----------------------------------------------------------

    pub async fn upsert_quota_source(
        &self,
        instance_id: &ProviderInstanceId,
        endpoint: &str,
        label: &str,
    ) -> Result<ProviderQuotaSource, ProviderServiceError> {
        self.get_instance(instance_id).await?;
        let url = reqwest::Url::parse(endpoint.trim()).map_err(|error| {
            ProviderServiceError::invalid(format!("invalid HTTP quota endpoint: {error}"))
        })?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(ProviderServiceError::invalid(
                "HTTP quota endpoint must use http or https",
            ));
        }
        let source = ProviderQuotaSource {
            instance_id: instance_id.clone(),
            endpoint: endpoint.trim().to_string(),
            label: label.trim().to_string(),
            updated_at: Utc::now(),
        };
        self.repository.upsert_quota_source(&source).await?;
        Ok(source)
    }

    pub async fn list_quota_sources(
        &self,
    ) -> Result<Vec<ProviderQuotaSource>, ProviderServiceError> {
        self.repository.list_quota_sources().await
    }

    pub async fn delete_quota_source(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<bool, ProviderServiceError> {
        self.repository.delete_quota_source(instance_id).await
    }

    /// Aggregates built-in driver usage snapshots plus configured HTTP quota sources.
    pub async fn usage_aggregate(
        &self,
        now: chrono::DateTime<Utc>,
    ) -> Result<ProviderUsageAggregate, ProviderServiceError> {
        let instances = self.repository.list_instances().await?;
        let statuses: HashMap<_, _> = self
            .repository
            .list_statuses()
            .await?
            .into_iter()
            .map(|snapshot| (snapshot.instance_id.clone(), snapshot))
            .collect();
        let sources: HashMap<_, _> = self
            .repository
            .list_quota_sources()
            .await?
            .into_iter()
            .map(|source| (source.instance_id.clone(), source))
            .collect();

        let mut accounts = Vec::new();
        for record in instances {
            let cached = statuses
                .get(record.instance_id())
                .and_then(|snapshot| snapshot.usage_limits.clone());
            let limits = if let Some(source) = sources.get(record.instance_id()) {
                match self.http_quota.fetch(source).await {
                    Ok(snapshot) => Some(snapshot),
                    Err(_) => cached,
                }
            } else {
                cached
            };
            if let Some(limits) = limits {
                let plan = record
                    .config
                    .driver_config
                    .as_ref()
                    .and_then(|config| {
                        config
                            .get("plan")
                            .or_else(|| config.get("planType"))
                            .and_then(serde_json::Value::as_str)
                    })
                    .map(str::to_string);
                accounts.push(UsageAccount {
                    instance_id: record.config.instance_id.clone(),
                    display_name: record.config.display_name.clone(),
                    driver: record.config.driver.clone(),
                    plan,
                    limits,
                });
            }
        }
        Ok(self.usage_aggregator.aggregate(accounts, now))
    }

    // ---- cockpit import -------------------------------------------------

    pub async fn preview_cockpit_import(
        &self,
        paths: CockpitImportPaths,
    ) -> Result<CockpitImportPreview, ProviderServiceError> {
        let importer = CockpitImporter::new(self.anchors.clone());
        let candidates = importer.discover(&paths)?;
        let existing = self.repository.list_instances().await?;
        Ok(importer.preview(candidates, &existing))
    }

    pub async fn apply_cockpit_import(
        &self,
        paths: CockpitImportPaths,
    ) -> Result<CockpitImportReport, ProviderServiceError> {
        self.apply_cockpit_import_with_progress(paths, None).await
    }

    pub async fn apply_cockpit_import_with_progress(
        &self,
        paths: CockpitImportPaths,
        progress: Option<ProgressCallback>,
    ) -> Result<CockpitImportReport, ProviderServiceError> {
        let importer = CockpitImporter::new(self.anchors.clone());
        let candidates = importer.discover(&paths)?;
        let existing = self.repository.list_instances().await?;
        let preview = importer.preview(candidates.clone(), &existing);

        let mut report = CockpitImportReport {
            skipped: preview.already_imported_count + preview.conflict_count,
            ..CockpitImportReport::default()
        };
        let total = preview.items.len() as u64;
        for (index, item) in preview.items.into_iter().enumerate() {
            if let Some(progress) = progress.as_ref() {
                progress(crate::runtime::ProviderProgress {
                    phase: "import".to_string(),
                    completed: index as u64,
                    total: Some(total),
                    message: Some(item.instance_id.to_string()),
                });
            }
            if item.status != crate::cockpit::CockpitImportItemStatus::New {
                continue;
            }
            let Some(candidate) = candidates
                .iter()
                .find(|candidate| candidate.instance_id == item.instance_id)
            else {
                continue;
            };
            let credential = candidate
                .credential
                .clone()
                .map(ProviderCredentialWrite::new);
            match self
                .create_instance(candidate.to_config(), credential)
                .await
            {
                Ok(record) => report.imported.push(record.config.instance_id),
                Err(error) => report.failed.push(crate::cockpit::CockpitImportFailure {
                    instance_id: item.instance_id,
                    message: error.user_message(),
                }),
            }
        }
        Ok(report)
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
