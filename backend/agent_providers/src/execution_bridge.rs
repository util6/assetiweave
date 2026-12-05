//! Production `AgentExecutionPort` implementation that routes `asset_core`
//! translation/Memory/prompt-optimization requests to provider instances.

use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    sync::{Arc, RwLock},
    time::{Duration, Instant},
};

use agent_contracts::{
    is_default_model_sentinel, provider::InteractionMode, AgentAvailabilitySnapshot,
    AgentExecutionCleanup, AgentExecutionErrorView, AgentExecutionMode, AgentExecutionObserver,
    AgentExecutionPhase, AgentExecutionPort, AgentExecutionPortError, AgentExecutionRequest,
    AgentExecutionResponse, AgentExecutionTarget, AgentTargetSummary, DriverKind,
    EnsureThreadRequest, MessageId, ModelDescriptor, ModelSelection, OpenSessionRequest,
    PermissionMode, PromptPackInput, PromptPacker, ProviderAdapter, ProviderAuthStatus,
    ProviderEvent, ProviderInstanceId, ProviderSession, ProviderSessionId, ProviderThreadBinding,
    ProviderTurnId, StartTurnRequest, T3CompatPacker, ThreadId, TurnId, TurnMessageInput,
    TurnTerminalStatus, TurnUsage,
};
use async_trait::async_trait;
use futures_util::StreamExt;
use tokio::sync::Mutex as AsyncMutex;

use crate::{
    domain::ProviderInstanceRecord,
    error::ProviderServiceError,
    execution_bridge_support::{
        close_session, elapsed_ms, interrupt_if_possible, notify_phase, port_contract_error,
        port_error, snapshot_text, thread_id_for,
    },
    execution_workspace::{finish_with_cleanup, ExecutionWorkspace},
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
    lease: SessionLease,
}

#[derive(Clone)]
struct CachedTarget {
    target_id: String,
    instance_id: Option<ProviderInstanceId>,
    driver: Option<DriverKind>,
    display_name: String,
    available: bool,
    installed: bool,
    connected: bool,
    version: Option<String>,
    error_code: Option<String>,
    error: Option<String>,
    models: Vec<ModelDescriptor>,
}

impl AssetCoreExecutionBridge {
    pub fn new(service: Arc<ProviderService>) -> Self {
        Self {
            service,
            persistent: Arc::new(AsyncMutex::new(HashMap::new())),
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
        let cached: Vec<CachedTarget> = snapshots
            .into_iter()
            .filter_map(|snapshot| {
                by_id.get(&snapshot.instance_id)?;
                Some(CachedTarget {
                    target_id: snapshot.instance_id.to_string(),
                    instance_id: Some(snapshot.instance_id.clone()),
                    driver: Some(snapshot.driver.clone()),
                    display_name: snapshot
                        .display_name
                        .clone()
                        .unwrap_or_else(|| snapshot.instance_id.to_string()),
                    available: snapshot.available && snapshot.enabled,
                    installed: snapshot.installed,
                    connected: snapshot.auth_status == ProviderAuthStatus::Authenticated,
                    version: snapshot.version.clone(),
                    error_code: snapshot.error_code.clone(),
                    error: snapshot.message.clone(),
                    models: snapshot.models.clone(),
                })
            })
            .collect();
        if let Ok(mut cache) = self.cache.write() {
            *cache = cached;
        }
        Ok(())
    }

    async fn resolve_target(
        &self,
        target: &AgentExecutionTarget,
    ) -> Result<ProviderInstanceRecord, AgentExecutionPortError> {
        if let Some(instance_id) = target.provider_instance_id.as_ref() {
            if let Some(record) = self.fetch_instance(instance_id).await? {
                if record.config.enabled {
                    return Ok(record);
                }
            }
        }

        if let Some(legacy) = target.legacy_agent_id.as_deref() {
            if let Ok(instance_id) = ProviderInstanceId::parse(legacy) {
                if let Some(record) = self.fetch_instance(&instance_id).await? {
                    if record.config.enabled {
                        return Ok(record);
                    }
                }
            }
            if let Ok(driver) = DriverKind::parse(legacy) {
                let instances = self.service.list_instances().await.map_err(port_error)?;
                let mut first_enabled = None;
                for record in instances
                    .into_iter()
                    .filter(|record| record.config.driver == driver && record.config.enabled)
                {
                    if first_enabled.is_none() {
                        first_enabled = Some(record.clone());
                    }
                    let cached = self
                        .service
                        .cached_status(&record.config.instance_id)
                        .await
                        .map_err(port_error)?;
                    if cached.is_some_and(|snapshot| snapshot.available) {
                        return Ok(record);
                    }
                }
                if let Some(record) = first_enabled {
                    return Ok(record);
                }
            }
        }

        Err(AgentExecutionPortError::AgentNotFound {
            target: target
                .preferred_target_id()
                .unwrap_or("unknown")
                .to_string(),
        })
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
            .or_else(|| self.service.manifest().default_model(record.driver()))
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

    async fn open_session(
        &self,
        record: &ProviderInstanceRecord,
        selection: &ModelSelection,
        thread_id: ThreadId,
        cwd: &Path,
        observer: Option<&dyn AgentExecutionObserver>,
    ) -> Result<Box<dyn ProviderSession>, AgentExecutionPortError> {
        let adapter: Arc<dyn ProviderAdapter> = self
            .service
            .registry()
            .get(record.driver())
            .ok_or_else(|| AgentExecutionPortError::AgentNotFound {
                target: record.config.instance_id.to_string(),
            })?;
        notify_phase(observer, AgentExecutionPhase::Spawning);
        let request = OpenSessionRequest {
            thread_id,
            provider_session_id: ProviderSessionId::parse(format!(
                "session-{}",
                uuid::Uuid::new_v4()
            ))
            .map_err(port_contract_error)?,
            instance_config: record.config.clone(),
            storage_layout: record.config.storage_layout,
            cwd: cwd.to_string_lossy().to_string(),
            extra_roots: Vec::new(),
            permission_mode: EXECUTION_PERMISSION_MODE,
            interaction_mode: InteractionMode::Default,
            model_selection: Some(selection.clone()),
            resume_native_thread_id: None,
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

    async fn run_one_shot(
        &self,
        request: &AgentExecutionRequest,
        record: ProviderInstanceRecord,
        observer: Option<Arc<dyn AgentExecutionObserver>>,
    ) -> Result<AgentExecutionResponse, AgentExecutionPortError> {
        let _lease = self.service.session_leases().acquire(record.driver().as_str());
        let started = Instant::now();
        let selection = self.model_selection(&record, &request.target);
        let thread_id = thread_id_for(&request.execution_id)?;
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
                observer.as_deref(),
            )
            .await?;
        let binding = self
            .ensure_thread(session.as_ref(), thread_id.clone(), &selection, None)
            .await?;
        let outcome = self
            .drive_turn(
                request,
                session.as_ref(),
                &binding,
                thread_id,
                &selection,
                observer.as_deref(),
            )
            .await;
        let cleanup = close_session(session.as_ref(), observer.as_deref()).await;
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
                let thread_id = thread_id_for(&context_key)?;
                let workspace = self.resolve_workspace(&record).await?;
                let session = self
                    .open_session(
                        &record,
                        &selection,
                        thread_id.clone(),
                        workspace.cwd(),
                        observer.as_deref(),
                    )
                    .await?;
                let binding = self
                    .ensure_thread(session.as_ref(), thread_id.clone(), &selection, None)
                    .await?;
                map.insert(
                    context_key.clone(),
                    Arc::new(AsyncMutex::new(PersistentEntry {
                        instance_id: record.config.instance_id.clone(),
                        session,
                        binding,
                        thread_id,
                        workspace: Some(workspace),
                        lease: self.service.session_leases().acquire(record.driver().as_str()),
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
            let _ = entry.session.close().await;
            let previous_workspace = entry.workspace.take();
            let workspace = self.resolve_workspace(&record).await?;
            entry.session = self
                .open_session(
                    &record,
                    &selection,
                    entry.thread_id.clone(),
                    workspace.cwd(),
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
            entry.instance_id = record.config.instance_id.clone();
            entry.lease = self.service.session_leases().acquire(record.driver().as_str());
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
            });
        }

        let outcome = self
            .drive_turn(
                request,
                entry.session.as_ref(),
                &entry.binding,
                entry.thread_id.clone(),
                &selection,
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
        })
    }

    async fn drive_turn(
        &self,
        request: &AgentExecutionRequest,
        session: &dyn ProviderSession,
        binding: &ProviderThreadBinding,
        thread_id: ThreadId,
        selection: &ModelSelection,
        observer: Option<&dyn AgentExecutionObserver>,
    ) -> Result<TurnOutcome, AgentExecutionPortError> {
        if self.cancelled.load(Ordering::Acquire) || request.cancellation.is_cancelled() {
            return Err(AgentExecutionPortError::Cancelled {
                message: "execution cancelled before start".to_string(),
            });
        }

        let turn_id =
            TurnId::parse(format!("turn-{}", uuid::Uuid::new_v4())).map_err(port_contract_error)?;
        let message_id = MessageId::parse(format!("msg-{}", uuid::Uuid::new_v4()))
            .map_err(port_contract_error)?;
        let packed = T3CompatPacker.pack(&PromptPackInput {
            raw_user_input: request.prompt.clone(),
            interaction_mode: InteractionMode::Default,
            handoff_context: None,
            app_context: Vec::new(),
        });
        notify_phase(observer, AgentExecutionPhase::Prompting);
        let mut stream = session.subscribe_events();
        session
            .start_turn(StartTurnRequest {
                thread_id: thread_id.clone(),
                turn_id: turn_id.clone(),
                binding: binding.clone(),
                message: TurnMessageInput {
                    message_id,
                    packed_prompt: packed,
                    attachments: Vec::new(),
                },
                model_selection: selection.clone(),
                permission_mode: EXECUTION_PERMISSION_MODE,
                interaction_mode: InteractionMode::Default,
                resume: false,
                continuation: false,
            })
            .await
            .map_err(AgentExecutionPortError::Provider)?;
        let mut text = String::new();
        let mut usage: Option<TurnUsage> = None;
        let mut provider_turn_id: Option<ProviderTurnId> = None;
        let mut terminal: Option<(
            TurnTerminalStatus,
            Option<agent_contracts::ProviderError>,
            bool,
        )> = None;
        let mut interactive_failure: Option<String> = None;
        let deadline = tokio::time::sleep(Duration::from_millis(
            request.limits.total_timeout_ms.max(1),
        ));
        tokio::pin!(deadline);

        while terminal.is_none() && interactive_failure.is_none() {
            if self.cancelled.load(Ordering::Acquire) {
                interrupt_if_possible(session, binding, provider_turn_id.as_ref()).await;
                return Err(AgentExecutionPortError::Cancelled {
                    message: "control plane shutting down".to_string(),
                });
            }
            tokio::select! {
                _ = request.cancellation.cancelled() => {
                    interrupt_if_possible(session, binding, provider_turn_id.as_ref()).await;
                    return Err(AgentExecutionPortError::Cancelled {
                        message: "execution cancelled".to_string(),
                    });
                }
                _ = &mut deadline => {
                    interrupt_if_possible(session, binding, provider_turn_id.as_ref()).await;
                    return Err(AgentExecutionPortError::Timeout {
                        message: format!("execution exceeded {} ms", request.limits.total_timeout_ms),
                    });
                }
                item = stream.next() => {
                    match item {
                        Some(Ok(event)) => {
                            if let Some(observer) = observer {
                                observer.on_event(&event);
                            }
                            match event {
                                ProviderEvent::TurnStarted { provider_turn_id: id, .. } => {
                                    provider_turn_id = id;
                                }
                                ProviderEvent::TextDelta { delta, .. } => {
                                    text.push_str(&delta);
                                    if text.len() > request.limits.text_bytes {
                                        interrupt_if_possible(session, binding, provider_turn_id.as_ref()).await;
                                        return Err(AgentExecutionPortError::OutputLimit { limit: request.limits.text_bytes });
                                    }
                                }
                                ProviderEvent::TextCompleted { full_text, .. } => {
                                    text = full_text;
                                    if text.len() > request.limits.text_bytes {
                                        interrupt_if_possible(session, binding, provider_turn_id.as_ref()).await;
                                        return Err(AgentExecutionPortError::OutputLimit { limit: request.limits.text_bytes });
                                    }
                                }
                                ProviderEvent::TurnUsageReported { usage: reported, .. } => {
                                    usage = Some(reported);
                                }
                                ProviderEvent::TurnTerminal { status, error, thread_reusable, .. } => {
                                    terminal = Some((status, error, thread_reusable));
                                }
                                ProviderEvent::ApprovalRequested { kind, .. } => {
                                    interactive_failure = Some(format!("provider requested interactive approval: {kind:?}"));
                                }
                                ProviderEvent::UserInputRequested { .. } => {
                                    interactive_failure = Some("provider requested interactive user input".to_string());
                                }
                                _ => {}
                            }
                        }
                        Some(Err(error)) => {
                            return Err(AgentExecutionPortError::Provider(error));
                        }
                        None => break,
                    }
                }
            }
        }

        if let Some(message) = interactive_failure {
            interrupt_if_possible(session, binding, provider_turn_id.as_ref()).await;
            return Err(AgentExecutionPortError::ExecutionFailed {
                code: "interactive_request_unsupported".to_string(),
                message,
                retryable: false,
            });
        }

        let Some((status, error, _reusable)) = terminal else {
            return Err(AgentExecutionPortError::ExecutionFailed {
                code: "session_closed_without_terminal".to_string(),
                message: "provider session ended without a terminal turn event".to_string(),
                retryable: true,
            });
        };
        match status {
            TurnTerminalStatus::Completed => {}
            TurnTerminalStatus::Failed => {
                return Err(error.map_or_else(
                    || AgentExecutionPortError::ExecutionFailed {
                        code: "turn_failed".to_string(),
                        message: "provider turn failed".to_string(),
                        retryable: false,
                    },
                    AgentExecutionPortError::Provider,
                ));
            }
            TurnTerminalStatus::Interrupted => {
                return Err(AgentExecutionPortError::ExecutionFailed {
                    code: "turn_interrupted".to_string(),
                    message: "provider turn was interrupted".to_string(),
                    retryable: true,
                });
            }
            TurnTerminalStatus::Cancelled => {
                return Err(AgentExecutionPortError::Cancelled {
                    message: "provider turn was cancelled".to_string(),
                });
            }
        }

        let text = text.trim().to_string();
        if text.is_empty() {
            return Err(AgentExecutionPortError::EmptyOutput {
                message: "provider returned empty text".to_string(),
            });
        }
        Ok(TurnOutcome { text, usage })
    }

    fn cached_targets_count(&self) -> usize {
        self.cache.read().map(|cache| cache.len()).unwrap_or(0)
    }
}

struct TurnOutcome {
    text: String,
    usage: Option<TurnUsage>,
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
        let observer = request.observer.clone();
        let response = match &request.mode {
            AgentExecutionMode::OneShot => self.run_one_shot(&request, record, observer).await,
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
        let entry = cache.and_then(|cache| {
            if let Some(instance_id) = target.provider_instance_id.as_ref() {
                cache
                    .iter()
                    .find(|entry| entry.instance_id.as_ref() == Some(instance_id))
                    .cloned()
            } else {
                target
                    .legacy_agent_id
                    .as_deref()
                    .and_then(|legacy| DriverKind::parse(legacy).ok())
                    .and_then(|driver| {
                        cache
                            .iter()
                            .find(|entry| entry.driver.as_ref() == Some(&driver))
                            .cloned()
                    })
            }
        });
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
            if let Some(instance_id) = target.provider_instance_id.as_ref() {
                if let Some(entry) = cache
                    .iter()
                    .find(|entry| entry.instance_id.as_ref() == Some(instance_id))
                {
                    return Ok(entry.models.clone());
                }
            }
            if let Some(legacy) = target.legacy_agent_id.as_deref() {
                if let Ok(driver) = DriverKind::parse(legacy) {
                    if let Some(entry) = cache
                        .iter()
                        .find(|entry| entry.driver.as_ref() == Some(&driver))
                    {
                        return Ok(entry.models.clone());
                    }
                    return Ok(self.service.manifest().models(&driver));
                }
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
                AgentAvailabilitySnapshot {
                    target_id: record.config.instance_id.to_string(),
                    available: snapshot.available && snapshot.enabled,
                    installed: snapshot.installed,
                    connected: snapshot.auth_status == ProviderAuthStatus::Authenticated,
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
        let models = adapter
            .discover_models(&record.config)
            .await
            .map_err(AgentExecutionPortError::Provider)?;
        Ok(self
            .service
            .manifest()
            .merge_models(record.driver(), models))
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

    fn cancel_all(&self) {
        self.cancelled.store(true, Ordering::Release);
        let persistent = Arc::clone(&self.persistent);
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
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

#[cfg(test)]
#[path = "execution_bridge_tests.rs"]
mod tests;
