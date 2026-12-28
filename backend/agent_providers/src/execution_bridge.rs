//! Production `AgentExecutionPort` implementation that routes `asset_core`
//! translation/Memory/prompt-optimization requests to provider instances.

use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    sync::{Arc, RwLock},
    time::Instant,
};

use agent_contracts::{
    is_default_model_sentinel, provider::InteractionMode, AgentAvailabilitySnapshot,
    AgentExecutionCleanup, AgentExecutionErrorView, AgentExecutionMode, AgentExecutionObserver,
    AgentExecutionPhase, AgentExecutionPort, AgentExecutionPortError, AgentExecutionRequest,
    AgentExecutionResponse, AgentExecutionTarget, AgentTargetSummary, DriverKind,
    EnsureThreadRequest, InferenceResponseFormat, InferenceStopReason, InstanceModelPreferences,
    ModelDescriptor, ModelSelection, OpenSessionRequest, PermissionMode, ProbeSessionReceipt,
    ProviderAdapter, ProviderInstanceId, ProviderSession, ProviderSessionId, ProviderThreadBinding,
    StructuredOutputMode, ThreadId, TurnUsage,
};
use async_trait::async_trait;
use tokio::sync::Mutex as AsyncMutex;

use crate::{
    acp_market::effective_runtime_driver,
    domain::ProviderInstanceRecord,
    error::ProviderServiceError,
    execution_bridge_support::{
        elapsed_ms, notify_phase, port_contract_error, port_error, snapshot_text, teardown_session,
        thread_id_for, TurnTracker,
    },
    execution_workspace::{finish_with_cleanup, ExecutionWorkspace},
    model_preferences::apply_model_preferences,
    service::ProviderService,
    session_leases::SessionLease,
};

/// Permission mode applied to every single-turn, non-interactive execution request.
///
/// The bridge never receives interactive approval on behalf of the user, so it must
/// not ask the provider for full autonomous access. `Supervised` keeps the provider
/// in approval-required mode; any approval or user-input request that still surfaces
/// is rejected immediately by [`AssetCoreExecutionBridge::drive_turn`] rather than
/// blocking the execution. Raising this to a more permissive mode is intentionally
/// not offered here — a caller that truly needs full access must opt in through a
/// dedicated path with its own justification.
const EXECUTION_PERMISSION_MODE: PermissionMode = PermissionMode::Supervised;

/// Routes asset-core executions to a specific provider instance or legacy agent id.
pub struct AssetCoreExecutionBridge {
    service: Arc<ProviderService>,
    persistent: Arc<AsyncMutex<HashMap<String, Arc<AsyncMutex<PersistentEntry>>>>>,
    scoped_ephemeral: scoped::ScopedEphemeralMap,
    cache: RwLock<Vec<CachedTarget>>,
    cancelled: AtomicBool,
}

impl std::fmt::Debug for AssetCoreExecutionBridge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AssetCoreExecutionBridge")
            .field("cached_targets", &self.cached_targets_count())
            .finish()
    }
}

struct PersistentEntry {
    instance_id: ProviderInstanceId,
    session: Box<dyn ProviderSession>,
    binding: ProviderThreadBinding,
    thread_id: ThreadId,
    /// Scratch workspace owned by this session, cleaned up when the entry goes away.
    workspace: Option<ExecutionWorkspace>,
    /// Keeps the runtime's active-session count up while this session is open, so
    /// its managed version directory cannot be uninstalled underneath it.
    leases: Vec<SessionLease>,
}

#[derive(Clone)]
struct CachedTarget {
    target_id: String,
    instance_id: Option<ProviderInstanceId>,
    driver: Option<DriverKind>,
    runtime_driver: Option<DriverKind>,
    display_name: String,
    available: bool,
    installed: bool,
    connected: bool,
    version: Option<String>,
    error_code: Option<String>,
    error: Option<String>,
    models: Vec<ModelDescriptor>,
    /// Favorite/hidden/order projection captured at cache-refresh time.
    preferences: InstanceModelPreferences,
    is_default_for_driver: bool,
}

impl AssetCoreExecutionBridge {
    pub fn new(service: Arc<ProviderService>) -> Self {
        Self {
            service,
            persistent: Arc::new(AsyncMutex::new(HashMap::new())),
            scoped_ephemeral: Arc::new(AsyncMutex::new(HashMap::new())),
            cache: RwLock::new(Vec::new()),
            cancelled: AtomicBool::new(false),
        }
    }

    pub fn service(&self) -> &Arc<ProviderService> {
        &self.service
    }

    /// Refreshes the synchronous availability/model mirror used by the trait's
    /// cached (non-async) methods.
    pub async fn refresh_cache(&self) -> Result<(), ProviderServiceError> {
        let snapshots = self.service.list_status_snapshots().await?;
        let instances = self.service.list_instances().await?;
        let by_id: HashMap<_, _> = instances
            .into_iter()
            .map(|record| (record.config.instance_id.clone(), record))
            .collect();
        let defaults = self.service.list_resolved_driver_defaults().await?;
        let preferences: HashMap<ProviderInstanceId, InstanceModelPreferences> = self
            .service
            .repository()
            .list_model_preferences()
            .await?
            .into_iter()
            .collect();
        let cached: Vec<CachedTarget> = snapshots
            .into_iter()
            .filter_map(|snapshot| {
                let record = by_id.get(&snapshot.instance_id)?;
                let connectivity = snapshot.connectivity_status();
                Some(CachedTarget {
                    target_id: snapshot.instance_id.to_string(),
                    instance_id: Some(snapshot.instance_id.clone()),
                    driver: Some(snapshot.driver.clone()),
                    runtime_driver: Some(effective_runtime_driver(&record.config)),
                    display_name: snapshot
                        .display_name
                        .clone()
                        .unwrap_or_else(|| snapshot.instance_id.to_string()),
                    available: snapshot.available
                        && snapshot.enabled
                        && !matches!(
                            connectivity,
                            agent_contracts::ConnectivityStatus::Disabled
                                | agent_contracts::ConnectivityStatus::Error
                                | agent_contracts::ConnectivityStatus::AuthRequired
                        ),
                    installed: snapshot.installed,
                    connected: connectivity == agent_contracts::ConnectivityStatus::Connected,
                    version: snapshot.version.clone(),
                    error_code: snapshot.error_code.clone(),
                    error: snapshot.message.clone(),
                    models: snapshot.models.clone(),
                    preferences: preferences
                        .get(&snapshot.instance_id)
                        .cloned()
                        .unwrap_or_default(),
                    is_default_for_driver: defaults.get(&record.config.driver)
                        == Some(&record.config.instance_id),
                })
            })
            .collect();
        if let Ok(mut cache) = self.cache.write() {
            *cache = cached;
        }
        Ok(())
    }

    async fn fetch_instance(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<Option<ProviderInstanceRecord>, AgentExecutionPortError> {
        self.service
            .repository()
            .get_instance(instance_id)
            .await
            .map_err(port_error)
    }

    fn model_selection(
        &self,
        record: &ProviderInstanceRecord,
        target: &AgentExecutionTarget,
    ) -> ModelSelection {
        let model = target
            .model
            .clone()
            .filter(|model| !model.trim().is_empty() && !is_default_model_sentinel(model))
            .or_else(|| record.config.default_model.clone())
            .unwrap_or_else(|| agent_contracts::DEFAULT_MODEL_SENTINEL.to_string());
        ModelSelection {
            instance_id: record.config.instance_id.clone(),
            model,
            options: BTreeMap::new(),
        }
    }

    /// Resolves the working directory for an execution.
    ///
    /// An explicit `isolated_dir` always wins and is used verbatim, so the user's
    /// intent is never overridden. Otherwise a fresh, uniquely named scratch dir
    /// is created under the managed cache anchor (`@cache/execution-scratch/<uuid>`)
    /// and must be cleaned up by the caller when the execution finishes.
    async fn resolve_workspace(
        &self,
        record: &ProviderInstanceRecord,
    ) -> Result<ExecutionWorkspace, AgentExecutionPortError> {
        ExecutionWorkspace::resolve(self.service.anchors(), record.config.isolated_dir.as_ref())
            .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn open_session(
        &self,
        record: &ProviderInstanceRecord,
        selection: &ModelSelection,
        thread_id: ThreadId,
        cwd: &Path,
        execution_mode: &AgentExecutionMode,
        extra_env: &BTreeMap<String, String>,
        observer: Option<&dyn AgentExecutionObserver>,
    ) -> Result<Box<dyn ProviderSession>, AgentExecutionPortError> {
        let adapter: Arc<dyn ProviderAdapter> = self
            .service
            .registry()
            .get(record.driver())
            .ok_or_else(|| AgentExecutionPortError::AgentNotFound {
                target: record.config.instance_id.to_string(),
            })?;
        let mut effective_config = self
            .service
            .effective_instance_config(record)
            .await
            .map_err(port_error)?;
        // Memory-only injection: never persisted to control_plane.sqlite.
        for (name, value) in extra_env {
            effective_config
                .env_overrides
                .retain(|var| var.name != *name);
            effective_config
                .env_overrides
                .push(agent_contracts::ProviderEnvVar {
                    name: name.clone(),
                    value: value.clone(),
                    sensitive: true,
                    secret_ref: None,
                });
        }
        notify_phase(observer, AgentExecutionPhase::Spawning);
        let request = OpenSessionRequest {
            thread_id,
            provider_session_id: ProviderSessionId::parse(format!(
                "session-{}",
                uuid::Uuid::new_v4()
            ))
            .map_err(port_contract_error)?,
            storage_layout: effective_config.storage_layout,
            instance_config: effective_config,
            cwd: cwd.to_string_lossy().to_string(),
            extra_roots: Vec::new(),
            permission_mode: EXECUTION_PERMISSION_MODE,
            interaction_mode: InteractionMode::Default,
            model_selection: Some(selection.clone()),
            resume_native_thread_id: None,
            execution_mode: match execution_mode {
                AgentExecutionMode::OneShot => Some(AgentExecutionMode::OneShot),
                AgentExecutionMode::ScopedEphemeral { .. } => Some(execution_mode.clone()),
                AgentExecutionMode::Persistent { .. } => None,
            },
        };
        notify_phase(observer, AgentExecutionPhase::Initializing);
        let session = adapter
            .open_session(request)
            .await
            .map_err(AgentExecutionPortError::Provider)?;
        notify_phase(observer, AgentExecutionPhase::CreatingSession);
        Ok(session)
    }

    async fn ensure_thread(
        &self,
        session: &dyn ProviderSession,
        thread_id: ThreadId,
        selection: &ModelSelection,
        existing: Option<ProviderThreadBinding>,
    ) -> Result<ProviderThreadBinding, AgentExecutionPortError> {
        session
            .ensure_thread(EnsureThreadRequest {
                thread_id,
                title: None,
                model_selection: selection.clone(),
                permission_mode: EXECUTION_PERMISSION_MODE,
                interaction_mode: InteractionMode::Default,
                existing_binding: existing,
                force_new_native_thread: false,
            })
            .await
            .map_err(AgentExecutionPortError::Provider)
    }

    fn acquire_instance_leases(&self, record: &ProviderInstanceRecord) -> Vec<SessionLease> {
        let effective = effective_runtime_driver(&record.config);
        let mut leases = vec![self.service.session_leases().acquire(effective.as_str())];
        if effective.as_str() != record.driver().as_str() {
            leases.push(
                self.service
                    .session_leases()
                    .acquire(record.driver().as_str()),
            );
        }
        leases
    }

    async fn run_one_shot(
        &self,
        request: &AgentExecutionRequest,
        record: ProviderInstanceRecord,
        observer: Option<Arc<dyn AgentExecutionObserver>>,
    ) -> Result<AgentExecutionResponse, AgentExecutionPortError> {
        let started = Instant::now();
        let selection = self.model_selection(&record, &request.target);
        let thread_id = thread_id_for(&request.execution_id)?;

        // Dispatch purely by capability contract: zero `DriverKind` branch.
        if let Some(adapter) = self.service.registry().get(record.driver()) {
            let effective_config = self
                .service
                .effective_instance_config(&record)
                .await
                .map_err(port_error)?;
            let declared = adapter
                .capabilities(&effective_config)
                .await
                .unwrap_or_default();
            if declared.supports_stateless_inference {
                return self
                    .run_stateless_inference(
                        adapter.as_ref(),
                        effective_config,
                        &record,
                        &declared,
                        request,
                        selection,
                        thread_id,
                        observer.as_deref(),
                        started,
                    )
                    .await;
            }
        }

        let _leases = self.acquire_instance_leases(&record);
        let workspace = self.resolve_workspace(&record).await?;
        let response = self
            .run_one_shot_in_workspace(
                request,
                &record,
                selection,
                thread_id,
                workspace.cwd(),
                observer.clone(),
                started,
            )
            .await;
        // Every one-shot outcome — success, provider/turn failure, or cancellation —
        // tears down the scratch dir. A teardown failure is surfaced rather than
        // swallowed so a leaked workspace cannot be mistaken for a clean run.
        let cleanup = workspace.cleanup().await;
        finish_with_cleanup(response, cleanup)
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_one_shot_in_workspace(
        &self,
        request: &AgentExecutionRequest,
        record: &ProviderInstanceRecord,
        selection: ModelSelection,
        thread_id: ThreadId,
        cwd: &Path,
        observer: Option<Arc<dyn AgentExecutionObserver>>,
        started: Instant,
    ) -> Result<AgentExecutionResponse, AgentExecutionPortError> {
        let session = self
            .open_session(
                record,
                &selection,
                thread_id.clone(),
                cwd,
                &request.mode,
                &request.extra_env,
                observer.as_deref(),
            )
            .await?;
        let binding = self
            .ensure_thread(session.as_ref(), thread_id.clone(), &selection, None)
            .await?;
        let mut tracker = TurnTracker::default();
        let outcome = self
            .drive_turn(
                request,
                session.as_ref(),
                &binding,
                thread_id,
                &selection,
                true,
                false,
                &mut tracker,
                observer.as_deref(),
            )
            .await;
        let cleanup =
            teardown_session(session.as_ref(), &binding, &tracker, observer.as_deref()).await;
        if let Some(native_id) = cleanup.native_session_id.clone() {
            self.service.emit_probe_session(ProbeSessionReceipt {
                driver: record.config.driver.clone(),
                instance_id: record.config.instance_id.clone(),
                native_session_id: native_id,
                origin: "internal_execution".to_string(),
                execution_purpose: Some(request.purpose.as_str().to_string()),
                session_deleted: cleanup.session_deleted == Some(true),
                created_at: chrono::Utc::now(),
            });
        }
        let _ = observer.as_ref().map(|obs| obs.on_cleanup(cleanup));

        let outcome = outcome?;
        Ok(AgentExecutionResponse {
            text: outcome.text,
            resolved_instance_id: Some(record.config.instance_id.clone()),
            resolved_agent_id: record.config.instance_id.to_string(),
            protocol: record.config.driver.as_str().to_string(),
            requested_model: Some(selection.model),
            elapsed_ms: elapsed_ms(started),
            replay_text: None,
            usage: outcome.usage,
            stop_reason: Some(InferenceStopReason::Stop),
            structured_output_mode: Some(turn_structured_output_mode(request)),
        })
    }

    async fn run_persistent(
        &self,
        request: &AgentExecutionRequest,
        record: ProviderInstanceRecord,
        context_key: String,
        replay: bool,
        restore_only: bool,
        observer: Option<Arc<dyn AgentExecutionObserver>>,
    ) -> Result<AgentExecutionResponse, AgentExecutionPortError> {
        let started = Instant::now();
        let selection = self.model_selection(&record, &request.target);
        let entry_handle = {
            let mut map = self.persistent.lock().await;
            if !map.contains_key(&context_key) {
                let leases = self.acquire_instance_leases(&record);
                let thread_id = thread_id_for(&context_key)?;
                let workspace = self.resolve_workspace(&record).await?;
                let session = self
                    .open_session(
                        &record,
                        &selection,
                        thread_id.clone(),
                        workspace.cwd(),
                        &request.mode,
                        &request.extra_env,
                        observer.as_deref(),
                    )
                    .await?;
                let binding = self
                    .ensure_thread(session.as_ref(), thread_id.clone(), &selection, None)
                    .await?;
                if let Some(native_id) = binding.native_thread_id.clone() {
                    self.service.emit_probe_session(ProbeSessionReceipt {
                        driver: record.config.driver.clone(),
                        instance_id: record.config.instance_id.clone(),
                        native_session_id: native_id,
                        origin: "internal_execution".to_string(),
                        execution_purpose: Some(request.purpose.as_str().to_string()),
                        session_deleted: false,
                        created_at: chrono::Utc::now(),
                    });
                }
                map.insert(
                    context_key.clone(),
                    Arc::new(AsyncMutex::new(PersistentEntry {
                        instance_id: record.config.instance_id.clone(),
                        session,
                        binding,
                        thread_id,
                        workspace: Some(workspace),
                        leases,
                    })),
                );
            }
            map.get(&context_key).cloned().ok_or_else(|| {
                AgentExecutionPortError::ExecutionFailed {
                    code: "persistent_entry_missing".to_string(),
                    message: "persistent session entry disappeared".to_string(),
                    retryable: true,
                }
            })?
        };

        let mut entry = entry_handle.lock().await;
        if entry.instance_id != record.config.instance_id {
            let new_leases = self.acquire_instance_leases(&record);
            let _ = entry.session.close().await;
            let previous_workspace = entry.workspace.take();
            let workspace = self.resolve_workspace(&record).await?;
            entry.session = self
                .open_session(
                    &record,
                    &selection,
                    entry.thread_id.clone(),
                    workspace.cwd(),
                    &request.mode,
                    &request.extra_env,
                    observer.as_deref(),
                )
                .await?;
            entry.binding = self
                .ensure_thread(
                    entry.session.as_ref(),
                    entry.thread_id.clone(),
                    &selection,
                    None,
                )
                .await?;
            if let Some(native_id) = entry.binding.native_thread_id.clone() {
                self.service.emit_probe_session(ProbeSessionReceipt {
                    driver: record.config.driver.clone(),
                    instance_id: record.config.instance_id.clone(),
                    native_session_id: native_id,
                    origin: "internal_execution".to_string(),
                    execution_purpose: Some(request.purpose.as_str().to_string()),
                    session_deleted: false,
                    created_at: chrono::Utc::now(),
                });
            }
            entry.instance_id = record.config.instance_id.clone();
            entry.leases = new_leases;
            entry.workspace = Some(workspace);
            if let Some(previous) = previous_workspace {
                if let Err(error) = previous.cleanup().await {
                    tracing::warn!(
                        error = %error,
                        "failed to clean previous persistent scratch workspace"
                    );
                }
            }
        }

        let mut replay_text = None;
        if replay || restore_only {
            if let Ok(snapshot) = entry
                .session
                .read_thread_snapshot(&entry.binding.provider_thread_id)
                .await
            {
                replay_text = Some(snapshot_text(&snapshot));
            }
        }

        if restore_only {
            return Ok(AgentExecutionResponse {
                text: String::new(),
                resolved_instance_id: Some(record.config.instance_id.clone()),
                resolved_agent_id: record.config.instance_id.to_string(),
                protocol: record.config.driver.as_str().to_string(),
                requested_model: Some(selection.model),
                elapsed_ms: elapsed_ms(started),
                replay_text,
                usage: None,
                stop_reason: None,
                structured_output_mode: None,
            });
        }

        let mut tracker = TurnTracker::default();
        let outcome = self
            .drive_turn(
                request,
                entry.session.as_ref(),
                &entry.binding,
                entry.thread_id.clone(),
                &selection,
                false,
                false,
                &mut tracker,
                observer.as_deref(),
            )
            .await;
        if let Some(observer) = observer.as_ref() {
            notify_phase(Some(observer.as_ref()), AgentExecutionPhase::CleaningUp);
            observer.on_cleanup(AgentExecutionCleanup {
                process_reaped: false,
                workspace_removed: false,
                failure_count: 0,
                session_closed: Some(false),
                session_deleted: None,
                native_session_id: entry
                    .binding
                    .native_thread_id
                    .clone()
                    .or_else(|| Some(entry.binding.provider_thread_id.as_str().to_string())),
            });
        }

        let outcome = outcome?;
        Ok(AgentExecutionResponse {
            text: outcome.text,
            resolved_instance_id: Some(record.config.instance_id.clone()),
            resolved_agent_id: record.config.instance_id.to_string(),
            protocol: record.config.driver.as_str().to_string(),
            requested_model: Some(selection.model),
            elapsed_ms: elapsed_ms(started),
            replay_text,
            usage: outcome.usage,
            stop_reason: Some(InferenceStopReason::Stop),
            structured_output_mode: Some(turn_structured_output_mode(request)),
        })
    }

    fn find_cached_entry<'a>(
        cache: &'a [CachedTarget],
        target: &AgentExecutionTarget,
    ) -> Option<&'a CachedTarget> {
        if let Some(instance_id) = target.provider_instance_id.as_ref() {
            return cache
                .iter()
                .find(|entry| entry.instance_id.as_ref() == Some(instance_id));
        }
        let legacy = target.legacy_agent_id.as_deref()?;
        if let Ok(instance_id) = ProviderInstanceId::parse(legacy) {
            if let Some(entry) = cache
                .iter()
                .find(|entry| entry.instance_id.as_ref() == Some(&instance_id))
            {
                return Some(entry);
            }
        }
        let driver = DriverKind::parse(legacy).ok()?;
        let matches_driver = |entry: &&CachedTarget| {
            entry.driver.as_ref() == Some(&driver) || entry.runtime_driver.as_ref() == Some(&driver)
        };
        cache
            .iter()
            .find(|entry| matches_driver(entry) && entry.is_default_for_driver && entry.available)
            .or_else(|| {
                cache
                    .iter()
                    .find(|entry| matches_driver(entry) && entry.is_default_for_driver)
            })
            .or_else(|| {
                cache
                    .iter()
                    .find(|entry| matches_driver(entry) && entry.available)
            })
            .or_else(|| cache.iter().find(matches_driver))
    }

    fn cached_targets_count(&self) -> usize {
        self.cache.read().map(|cache| cache.len()).unwrap_or(0)
    }

    /// Runs a single isolated `OneShot` verification turn without going through cached
    /// workload-capability admission, preserving lease acquisition, strict no-tool locking,
    /// teardown, and cleanup telemetry.
    pub(crate) async fn execute_one_shot_for_verification(
        &self,
        record: ProviderInstanceRecord,
        request: AgentExecutionRequest,
    ) -> Result<AgentExecutionResponse, AgentExecutionPortError> {
        request.validate()?;
        if request.cancellation.is_cancelled() || self.cancelled.load(Ordering::Acquire) {
            return Err(AgentExecutionPortError::Cancelled {
                message: "verification cancelled before start".to_string(),
            });
        }
        if !record.config.enabled {
            return Err(AgentExecutionPortError::AgentNotFound {
                target: record.config.instance_id.to_string(),
            });
        }
        let observer = request.observer.clone();
        self.run_one_shot(&request, record, observer).await
    }
}

struct TurnOutcome {
    text: String,
    usage: Option<TurnUsage>,
}

fn turn_structured_output_mode(request: &AgentExecutionRequest) -> StructuredOutputMode {
    match request
        .structured_input
        .as_ref()
        .and_then(|input| input.response_format.as_ref())
    {
        Some(InferenceResponseFormat::JsonObject | InferenceResponseFormat::JsonSchema { .. }) => {
            StructuredOutputMode::PromptJsonFallback
        }
        None | Some(InferenceResponseFormat::Text) => StructuredOutputMode::PlainText,
    }
}

#[async_trait]
impl AgentExecutionPort for AssetCoreExecutionBridge {
    async fn execute(
        &self,
        request: AgentExecutionRequest,
    ) -> Result<AgentExecutionResponse, AgentExecutionPortError> {
        request.validate()?;
        if request.cancellation.is_cancelled() {
            return Err(AgentExecutionPortError::Cancelled {
                message: "execution cancelled before start".to_string(),
            });
        }
        if self.cancelled.load(Ordering::Acquire) {
            return Err(AgentExecutionPortError::Cancelled {
                message: "control plane is shutting down".to_string(),
            });
        }
        let record = self.resolve_target(&request.target).await?;
        // Admission runs before anything can spawn: `open_session` is the only place a child
        // process is created, and a refused execution must never reach it.
        self.admit_capabilities(request.purpose, &record).await?;
        let observer = request.observer.clone();
        let instance_id = record.config.instance_id.clone();
        let is_restore_only = matches!(
            request.mode,
            AgentExecutionMode::Persistent {
                restore_only: true,
                ..
            }
        );
        let response = match &request.mode {
            AgentExecutionMode::OneShot => self.run_one_shot(&request, record, observer).await,
            AgentExecutionMode::ScopedEphemeral { scope_key } => {
                self.run_scoped_ephemeral(&request, record, scope_key.clone(), observer)
                    .await
            }
            AgentExecutionMode::Persistent {
                context_key,
                replay,
                restore_only,
            } => {
                self.run_persistent(
                    &request,
                    record,
                    context_key.clone(),
                    *replay,
                    *restore_only,
                    observer,
                )
                .await
            }
        };
        match &response {
            Ok(_) if !is_restore_only => {
                let _ = self.service.record_runtime_recovery(&instance_id).await;
            }
            Err(AgentExecutionPortError::Provider(provider_error)) => {
                let _ = self
                    .service
                    .record_runtime_failure(&instance_id, provider_error)
                    .await;
            }
            _ => {}
        }
        if let Err(error) = self.refresh_cache().await {
            let _ = error;
        }
        response
    }

    fn check_availability_cached(
        &self,
        target: &AgentExecutionTarget,
    ) -> AgentAvailabilitySnapshot {
        let cache = self.cache.read().ok();
        let target_id = target.preferred_target_id().unwrap_or_default().to_string();
        let entry = cache
            .as_deref()
            .and_then(|entries| Self::find_cached_entry(entries, target).cloned());
        match entry {
            Some(entry) => AgentAvailabilitySnapshot {
                target_id: entry.target_id,
                available: entry.available,
                installed: entry.installed,
                connected: entry.connected,
                version: entry.version,
                error_code: entry.error_code,
                error: entry.error,
            },
            None => AgentAvailabilitySnapshot {
                target_id,
                available: false,
                installed: false,
                connected: false,
                version: None,
                error_code: Some("agent_not_found".to_string()),
                error: Some("The selected AI agent is not registered.".to_string()),
            },
        }
    }

    fn discover_models_cached(
        &self,
        target: &AgentExecutionTarget,
    ) -> Result<Vec<ModelDescriptor>, AgentExecutionPortError> {
        if let Ok(cache) = self.cache.read() {
            if let Some(entry) = Self::find_cached_entry(&cache, target) {
                return Ok(apply_model_preferences(
                    entry.models.clone(),
                    &entry.preferences,
                ));
            }
        }
        Ok(Vec::new())
    }

    async fn check_connection(&self, target: &AgentExecutionTarget) -> AgentAvailabilitySnapshot {
        let Ok(record) = self.resolve_target(target).await else {
            return self.check_availability_cached(target);
        };
        match self
            .service
            .refresh_status(&record.config.instance_id, None)
            .await
        {
            Ok(snapshot) => {
                let _ = self.refresh_cache().await;
                let connectivity = snapshot.connectivity_status();
                AgentAvailabilitySnapshot {
                    target_id: record.config.instance_id.to_string(),
                    available: snapshot.available
                        && snapshot.enabled
                        && !matches!(
                            connectivity,
                            agent_contracts::ConnectivityStatus::Disabled
                                | agent_contracts::ConnectivityStatus::Error
                                | agent_contracts::ConnectivityStatus::AuthRequired
                        ),
                    installed: snapshot.installed,
                    connected: connectivity == agent_contracts::ConnectivityStatus::Connected,
                    version: snapshot.version,
                    error_code: snapshot.error_code,
                    error: snapshot.message,
                }
            }
            Err(error) => AgentAvailabilitySnapshot {
                target_id: record.config.instance_id.to_string(),
                available: false,
                installed: false,
                connected: false,
                version: None,
                error_code: Some(error.code().to_string()),
                error: Some(error.user_message()),
            },
        }
    }

    async fn discover_models(
        &self,
        target: &AgentExecutionTarget,
    ) -> Result<Vec<ModelDescriptor>, AgentExecutionPortError> {
        let record = self.resolve_target(target).await?;
        let adapter = self
            .service
            .registry()
            .get(record.driver())
            .ok_or_else(|| AgentExecutionPortError::AgentNotFound {
                target: record.config.instance_id.to_string(),
            })?;
        let effective_config = self
            .service
            .effective_instance_config(&record)
            .await
            .map_err(port_error)?;
        let models = adapter
            .discover_models(&effective_config)
            .await
            .map_err(AgentExecutionPortError::Provider)?;
        let merged = self
            .service
            .manifest()
            .enrich_models(record.driver(), models);
        let preferences = self
            .service
            .model_preferences(&record.config.instance_id)
            .await
            .unwrap_or_default();
        Ok(apply_model_preferences(merged, &preferences))
    }

    fn list_available_targets(&self) -> Vec<AgentTargetSummary> {
        self.cache
            .read()
            .map(|cache| {
                cache
                    .iter()
                    .map(|entry| AgentTargetSummary {
                        target_id: entry.target_id.clone(),
                        provider_instance_id: entry.instance_id.clone(),
                        display_name: entry.display_name.clone(),
                        available: entry.available,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    async fn list_binding_candidates(&self) -> Vec<agent_contracts::AgentBindingCandidate> {
        self.binding_candidates().await
    }

    async fn close_scoped_ephemeral(
        &self,
        scope_key: &str,
    ) -> Result<Option<AgentExecutionCleanup>, AgentExecutionPortError> {
        self.teardown_scoped_ephemeral(scope_key, None).await
    }

    fn drop_scoped_ephemeral(&self, scope_key: &str) {
        self.spawn_drop_scoped_ephemeral(scope_key);
    }

    fn cancel_all(&self) {
        self.cancelled.store(true, Ordering::Release);
        let persistent = Arc::clone(&self.persistent);
        let scoped_ephemeral = Arc::clone(&self.scoped_ephemeral);
        let service = Arc::clone(&self.service);
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                Self::teardown_all_scoped_in(scoped_ephemeral, service).await;
                let entries: Vec<_> = {
                    let mut map = persistent.lock().await;
                    map.drain().map(|(_, entry)| entry).collect()
                };
                for entry in entries {
                    let mut entry = entry.lock().await;
                    let _ = entry.session.close().await;
                    if let Some(workspace) = entry.workspace.take() {
                        if let Err(error) = workspace.cleanup().await {
                            tracing::warn!(
                                error = %error,
                                "failed to clean persistent scratch workspace on shutdown"
                            );
                        }
                    }
                }
            });
        }
    }
}

/// Maps a bridge error into the structured view persisted by asset_core.
pub fn execution_error_view(error: &AgentExecutionPortError) -> AgentExecutionErrorView {
    error.to_view()
}

// The single-turn event pump lives in a sibling file but stays a child module of
// `execution_bridge` so it can read the bridge's private shutdown flag.
#[path = "execution_bridge_turn.rs"]
mod turn;

// Capability-aware binding candidates for the「AI 业务绑定」view (Issue 407). Also a child
// module so it can read the bridge's private `service` handle without touching any
// existing hunk of this file.
#[path = "execution_bridge_bindings.rs"]
mod bindings;

// The capability admission gate lives in a sibling file for the same file-size reason.
#[path = "execution_bridge_gate.rs"]
mod gate;

// Stateless inference dispatch lives in a sibling file to keep this module under size limits.
#[path = "execution_bridge_inference.rs"]
mod inference;

// Task-scoped traceless multi-turn lifecycle lives in a sibling file (ADR-0031).
#[path = "execution_bridge_scoped.rs"]
mod scoped;

#[cfg(test)]
#[path = "execution_bridge_tests.rs"]
mod tests;
