//! Shared in-memory provider adapter/session doubles for `agent_providers` tests.

use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use agent_contracts::{
    DriverKind, EnsureThreadRequest, ForkThreadRequest, InterruptTurnRequest, ModelDescriptor,
    OpenSessionRequest, PermissionMode, ProbeMode, ProviderAdapter, ProviderCapabilities,
    ProviderError, ProviderEvent, ProviderEventStream, ProviderHealthState, ProviderInstanceConfig,
    ProviderInstanceId, ProviderSession, ProviderSessionId, ProviderStatusSnapshot,
    ProviderThreadBinding, ProviderThreadId, ProviderThreadSnapshot, ProviderTurnId,
    RollbackThreadRequest, RuntimeRequestResponse, StartTurnRequest, SteerTurnRequest,
    TurnTerminalStatus, TurnUsage, UsageLimitsSnapshot, UsageReadPermit,
};
use async_trait::async_trait;
use chrono::Utc;
use futures_util::stream;

use crate::{
    paths::{ControlPlanePaths, PathAnchors},
    service::{ProviderService, ProviderServiceOptions},
};

#[derive(Clone, Debug)]
enum ProbeBehavior {
    Ready,
    Error(ProviderError),
}

#[derive(Clone, Debug)]
enum DiscoverBehavior {
    Ready,
    Empty,
    Error(ProviderError),
}

/// Configurable adapter double; counts sessions so tests can prove passive hydration
/// never spawns child processes.
pub struct FakeAdapter {
    driver: DriverKind,
    ready: Mutex<ProbeBehavior>,
    models: Mutex<Vec<ModelDescriptor>>,
    usage: Mutex<Option<UsageLimitsSnapshot>>,
    open_sessions: AtomicUsize,
    probe_modes: Mutex<Vec<ProbeMode>>,
    last_instance: Mutex<Option<ProviderInstanceId>>,
    response_text: Mutex<String>,
    response_usage: Mutex<Option<TurnUsage>>,
    terminal: Mutex<(TurnTerminalStatus, Option<ProviderError>)>,
    snapshot_messages: Mutex<Vec<serde_json::Value>>,
    closed_sessions: Arc<AtomicUsize>,
    interrupts: Arc<AtomicUsize>,
    last_open_request: Mutex<Option<OpenSessionRequest>>,
    permission_requests: Arc<Mutex<Vec<PermissionMode>>>,
    runtime_request_responses: Arc<Mutex<Vec<RuntimeRequestResponse>>>,
    injected_events: Mutex<Vec<ProviderEvent>>,
    discovered_models: Mutex<Option<Vec<ModelDescriptor>>>,
    discover_behavior: Mutex<DiscoverBehavior>,
    discover_delay: Mutex<Option<Duration>>,
    discoveries: AtomicUsize,
    last_discover_config: Mutex<Option<ProviderInstanceConfig>>,
    declared_capabilities: Mutex<ProviderCapabilities>,
    probe_state: Mutex<agent_contracts::CapabilityProbeState>,
    auth_status: Mutex<agent_contracts::ProviderAuthStatus>,
    teardown_order: Arc<Mutex<Vec<&'static str>>>,
    delete_supported: std::sync::atomic::AtomicBool,
    close_wedges: std::sync::atomic::AtomicBool,
    capability_handshakes: AtomicUsize,
    handshake_version: Mutex<Option<String>>,
    usage_reads: AtomicUsize,
}

impl FakeAdapter {
    pub fn new(driver: DriverKind) -> Self {
        Self {
            driver,
            ready: Mutex::new(ProbeBehavior::Ready),
            models: Mutex::new(vec![ModelDescriptor::simple("fake-model", "Fake Model")]),
            usage: Mutex::new(None),
            open_sessions: AtomicUsize::new(0),
            probe_modes: Mutex::new(Vec::new()),
            last_instance: Mutex::new(None),
            response_text: Mutex::new("fake response".to_string()),
            response_usage: Mutex::new(None),
            terminal: Mutex::new((TurnTerminalStatus::Completed, None)),
            snapshot_messages: Mutex::new(Vec::new()),
            closed_sessions: Arc::new(AtomicUsize::new(0)),
            interrupts: Arc::new(AtomicUsize::new(0)),
            last_open_request: Mutex::new(None),
            permission_requests: Arc::new(Mutex::new(Vec::new())),
            runtime_request_responses: Arc::new(Mutex::new(Vec::new())),
            injected_events: Mutex::new(Vec::new()),
            discovered_models: Mutex::new(None),
            discover_behavior: Mutex::new(DiscoverBehavior::Ready),
            discover_delay: Mutex::new(None),
            discoveries: AtomicUsize::new(0),
            last_discover_config: Mutex::new(None),
            declared_capabilities: Mutex::new(capabilities()),
            probe_state: Mutex::new(agent_contracts::CapabilityProbeState::Confirmed),
            auth_status: Mutex::new(agent_contracts::ProviderAuthStatus::Authenticated),
            teardown_order: Arc::new(Mutex::new(Vec::new())),
            delete_supported: std::sync::atomic::AtomicBool::new(true),
            close_wedges: std::sync::atomic::AtomicBool::new(false),
            capability_handshakes: AtomicUsize::new(0),
            handshake_version: Mutex::new(Some("9.9.9".to_string())),
            usage_reads: AtomicUsize::new(0),
        }
    }

    /// Makes `delete_session` report the protocol as not declaring deletion.
    pub fn set_delete_unsupported(&self) {
        self.delete_supported
            .store(false, std::sync::atomic::Ordering::SeqCst);
    }

    /// How many times the zero-session capability handshake seam was called.
    pub fn capability_handshakes(&self) -> usize {
        self.capability_handshakes.load(Ordering::SeqCst)
    }

    /// How many times the quota seam was reached. This is the number the `ManualOnly`
    /// guard must keep at zero for an automatic flow.
    pub fn usage_reads(&self) -> usize {
        self.usage_reads.load(Ordering::SeqCst)
    }

    /// Overrides the version the zero-session handshake reports.
    pub fn set_handshake_version(&self, version: Option<&str>) {
        *self.handshake_version.lock().expect("lock") = version.map(str::to_string);
    }

    /// Makes `close` never resolve, modelling an agent whose connection wedges.
    pub fn set_close_wedges(&self) {
        self.close_wedges
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// The teardown calls the bridge made, in order.
    pub fn teardown_order(&self) -> Vec<&'static str> {
        self.teardown_order.lock().expect("lock").clone()
    }

    /// Overrides the capability contract the double advertises.
    pub fn set_declared_capabilities(&self, capabilities: ProviderCapabilities) {
        *self.declared_capabilities.lock().expect("lock") = capabilities;
    }

    /// Returns the capability contract the double currently advertises.
    pub fn declared_capabilities(&self) -> ProviderCapabilities {
        self.declared_capabilities.lock().expect("lock").clone()
    }

    /// Overrides how trustworthy the advertised capabilities are.
    pub fn set_capability_probe_state(&self, state: agent_contracts::CapabilityProbeState) {
        *self.probe_state.lock().expect("lock") = state;
    }

    /// Overrides the catalog returned by dynamic discovery (defaults to [`Self::set_models`]).
    pub fn set_discovered_models(&self, models: Vec<ModelDescriptor>) {
        *self.discovered_models.lock().expect("lock") = Some(models);
    }

    /// Makes dynamic discovery report an empty catalog (a successful but unusable probe).
    pub fn set_discover_empty(&self) {
        *self.discover_behavior_slot() = DiscoverBehavior::Empty;
    }

    /// Makes dynamic discovery fail with `error` (handshake/protocol failures).
    pub fn set_discover_error(&self, error: ProviderError) {
        *self.discover_behavior_slot() = DiscoverBehavior::Error(error);
    }

    /// Restores dynamic discovery to returning the configured catalog.
    pub fn set_discover_ready(&self) {
        *self.discover_behavior_slot() = DiscoverBehavior::Ready;
    }

    /// Delays dynamic discovery so single-flight coalescing is observable.
    pub fn set_discover_delay(&self, delay: Duration) {
        *self.discover_delay.lock().expect("lock") = Some(delay);
    }

    /// Number of `discover_models` calls, used to prove coalescing and cheap passive reads.
    pub fn discovery_count(&self) -> usize {
        self.discoveries.load(Ordering::SeqCst)
    }

    fn discover_behavior_slot(&self) -> std::sync::MutexGuard<'_, DiscoverBehavior> {
        self.discover_behavior.lock().expect("lock")
    }

    pub fn set_response_text(&self, text: impl Into<String>) {
        *self.response_text.lock().expect("lock") = text.into();
    }

    pub fn set_response_usage(&self, usage: TurnUsage) {
        *self.response_usage.lock().expect("lock") = Some(usage);
    }

    pub fn set_terminal(&self, status: TurnTerminalStatus, error: Option<ProviderError>) {
        *self.terminal.lock().expect("lock") = (status, error);
    }

    pub fn set_models(&self, models: Vec<ModelDescriptor>) {
        *self.models.lock().expect("lock") = models;
    }

    pub fn set_usage(&self, usage: UsageLimitsSnapshot) {
        *self.usage.lock().expect("lock") = Some(usage);
    }

    pub fn set_probe_error(&self, error: ProviderError) {
        *self.ready.lock().expect("lock") = ProbeBehavior::Error(error);
    }

    pub fn set_probe_ready(&self) {
        *self.ready.lock().expect("lock") = ProbeBehavior::Ready;
    }

    /// Makes `probe_status` report a given connectivity verdict.
    ///
    /// The ACP-family drivers never assign an auth status at all, so their snapshot keeps the
    /// control plane's `Unknown` default; a double that could only ever answer
    /// `Authenticated` could not express that state.
    pub fn set_auth_status(&self, status: agent_contracts::ProviderAuthStatus) {
        *self.auth_status.lock().expect("lock") = status;
    }

    pub fn set_snapshot_messages(&self, messages: Vec<serde_json::Value>) {
        *self.snapshot_messages.lock().expect("lock") = messages;
    }

    /// Injects protocol events the session replays after `TurnStarted`, before the
    /// terminal event. Used to replay interactive approval/user-input frames.
    pub fn set_injected_events(&self, events: Vec<ProviderEvent>) {
        *self.injected_events.lock().expect("lock") = events;
    }

    /// The last [`OpenSessionRequest`] the adapter received (cwd + permission mode).
    pub fn last_open_request(&self) -> Option<OpenSessionRequest> {
        self.last_open_request.lock().expect("lock").clone()
    }

    /// Permission modes recorded across `ensure_thread` and `start_turn` calls.
    pub fn permission_modes(&self) -> Vec<PermissionMode> {
        self.permission_requests.lock().expect("lock").clone()
    }

    pub fn open_session_count(&self) -> usize {
        self.open_sessions.load(Ordering::SeqCst)
    }

    pub fn probe_modes(&self) -> Vec<ProbeMode> {
        self.probe_modes.lock().expect("lock").clone()
    }

    pub fn last_instance(&self) -> Option<ProviderInstanceId> {
        self.last_instance.lock().expect("lock").clone()
    }

    pub fn closed_sessions(&self) -> usize {
        self.closed_sessions.load(Ordering::SeqCst)
    }

    pub fn interrupts(&self) -> usize {
        self.interrupts.load(Ordering::SeqCst)
    }

    pub fn runtime_request_responses(&self) -> Vec<RuntimeRequestResponse> {
        self.runtime_request_responses.lock().expect("lock").clone()
    }

    pub fn last_discover_config(&self) -> Option<ProviderInstanceConfig> {
        self.last_discover_config.lock().expect("lock").clone()
    }
}

#[async_trait]
impl ProviderAdapter for FakeAdapter {
    fn driver_kind(&self) -> DriverKind {
        self.driver.clone()
    }

    async fn capabilities(
        &self,
        _config: &ProviderInstanceConfig,
    ) -> Result<ProviderCapabilities, ProviderError> {
        Ok(self.declared_capabilities())
    }

    async fn probe_capabilities(
        &self,
        _config: &ProviderInstanceConfig,
    ) -> Result<agent_contracts::CapabilityProbe, ProviderError> {
        self.capability_handshakes.fetch_add(1, Ordering::SeqCst);
        match self.ready.lock().expect("lock").clone() {
            ProbeBehavior::Error(error) => Err(error),
            ProbeBehavior::Ready => Ok(agent_contracts::CapabilityProbe {
                capabilities: {
                    let mut capabilities = self.declared_capabilities();
                    capabilities.probe_state = agent_contracts::CapabilityProbeState::Confirmed;
                    capabilities
                },
                probed_version: self.handshake_version.lock().expect("lock").clone(),
                auth_method: Some("cli".to_string()),
            }),
        }
    }

    async fn probe_status(
        &self,
        config: &ProviderInstanceConfig,
        mode: ProbeMode,
    ) -> Result<ProviderStatusSnapshot, ProviderError> {
        self.probe_modes.lock().expect("lock").push(mode);
        match self.ready.lock().expect("lock").clone() {
            ProbeBehavior::Error(error) => Err(error),
            ProbeBehavior::Ready => Ok(ProviderStatusSnapshot {
                instance_id: config.instance_id.clone(),
                driver: self.driver.clone(),
                display_name: config.display_name.clone(),
                enabled: config.enabled,
                installed: true,
                available: true,
                state: ProviderHealthState::Ready,
                auth_status: *self.auth_status.lock().expect("lock"),
                account_identifier: config.account_identifier.clone(),
                version: Some("1.0.0".to_string()),
                probed_version: None,
                probed_config_fingerprint: None,
                capabilities: {
                    // The confirmation state qualifies the capabilities it travels with, so the
                    // double stamps it onto the snapshot instead of reporting it separately.
                    let mut capabilities = self.declared_capabilities();
                    capabilities.probe_state = *self.probe_state.lock().expect("lock");
                    capabilities
                },
                models: self.models.lock().expect("lock").clone(),
                models_retained: false,
                usage_limits: self.usage.lock().expect("lock").clone(),
                checked_at: Utc::now(),
                error_code: None,
                message: None,
                retryable: None,
                cooldown_until: None,
                model_verifications: Default::default(),
                last_probe_session: None,
            }),
        }
    }

    async fn discover_models(
        &self,
        config: &ProviderInstanceConfig,
    ) -> Result<Vec<ModelDescriptor>, ProviderError> {
        self.discoveries.fetch_add(1, Ordering::SeqCst);
        *self.last_discover_config.lock().expect("lock") = Some(config.clone());
        let delay = *self.discover_delay.lock().expect("lock");
        if let Some(delay) = delay {
            tokio::time::sleep(delay).await;
        }
        match self.discover_behavior.lock().expect("lock").clone() {
            DiscoverBehavior::Error(error) => Err(error),
            DiscoverBehavior::Empty => Ok(Vec::new()),
            DiscoverBehavior::Ready => Ok(self
                .discovered_models
                .lock()
                .expect("lock")
                .clone()
                .unwrap_or_else(|| self.models.lock().expect("lock").clone())),
        }
    }

    async fn read_usage_limits(
        &self,
        _config: &ProviderInstanceConfig,
        _permit: UsageReadPermit,
    ) -> Result<Option<UsageLimitsSnapshot>, ProviderError> {
        self.usage_reads.fetch_add(1, Ordering::SeqCst);
        Ok(self.usage.lock().expect("lock").clone())
    }

    async fn open_session(
        &self,
        input: OpenSessionRequest,
    ) -> Result<Box<dyn ProviderSession>, ProviderError> {
        self.open_sessions.fetch_add(1, Ordering::SeqCst);
        *self.last_instance.lock().expect("lock") = Some(input.instance_config.instance_id.clone());
        *self.last_open_request.lock().expect("lock") = Some(input.clone());
        let (events, _) = tokio::sync::broadcast::channel(128);
        Ok(Box::new(FakeSession {
            driver: self.driver.clone(),
            instance_id: input.instance_config.instance_id.clone(),
            capabilities: self.declared_capabilities(),
            events,
            text: self.response_text.lock().expect("lock").clone(),
            usage: self.response_usage.lock().expect("lock").clone(),
            terminal: self.terminal.lock().expect("lock").clone(),
            snapshot_messages: self.snapshot_messages.lock().expect("lock").clone(),
            closed: Arc::clone(&self.closed_sessions),
            interrupts: Arc::clone(&self.interrupts),
            usage_limits: self.usage.lock().expect("lock").clone(),
            permission_requests: Arc::clone(&self.permission_requests),
            runtime_request_responses: Arc::clone(&self.runtime_request_responses),
            injected_events: self.injected_events.lock().expect("lock").clone(),
            teardown_order: Arc::clone(&self.teardown_order),
            delete_supported: self
                .delete_supported
                .load(std::sync::atomic::Ordering::SeqCst),
            close_wedges: self.close_wedges.load(std::sync::atomic::Ordering::SeqCst),
        }))
    }
}

pub struct FakeSession {
    driver: DriverKind,
    instance_id: ProviderInstanceId,
    capabilities: ProviderCapabilities,
    events: tokio::sync::broadcast::Sender<ProviderEvent>,
    text: String,
    usage: Option<TurnUsage>,
    terminal: (TurnTerminalStatus, Option<ProviderError>),
    snapshot_messages: Vec<serde_json::Value>,
    closed: Arc<AtomicUsize>,
    interrupts: Arc<AtomicUsize>,
    usage_limits: Option<UsageLimitsSnapshot>,
    permission_requests: Arc<Mutex<Vec<PermissionMode>>>,
    runtime_request_responses: Arc<Mutex<Vec<RuntimeRequestResponse>>>,
    injected_events: Vec<ProviderEvent>,
    teardown_order: Arc<Mutex<Vec<&'static str>>>,
    delete_supported: bool,
    close_wedges: bool,
}

#[async_trait]
impl ProviderSession for FakeSession {
    fn instance_id(&self) -> &ProviderInstanceId {
        &self.instance_id
    }

    fn driver_kind(&self) -> DriverKind {
        self.driver.clone()
    }

    fn provider_session_id(&self) -> &ProviderSessionId {
        static SESSION_ID: std::sync::OnceLock<ProviderSessionId> = std::sync::OnceLock::new();
        SESSION_ID.get_or_init(|| {
            ProviderSessionId::parse("fake-session").expect("static session id is valid")
        })
    }

    fn capabilities(&self) -> &ProviderCapabilities {
        &self.capabilities
    }

    fn subscribe_events(&self) -> ProviderEventStream {
        let receiver = self.events.subscribe();
        Box::pin(stream::unfold(receiver, |mut receiver| async move {
            loop {
                match receiver.recv().await {
                    Ok(event) => return Some((Ok(event), receiver)),
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return None,
                }
            }
        }))
    }

    async fn ensure_thread(
        &self,
        input: EnsureThreadRequest,
    ) -> Result<ProviderThreadBinding, ProviderError> {
        self.permission_requests
            .lock()
            .expect("lock")
            .push(input.permission_mode);
        Ok(ProviderThreadBinding {
            provider_thread_id: ProviderThreadId::parse(format!(
                "provider-thread-{}",
                input.thread_id
            ))
            .map_err(|_| ProviderError::Validation {
                message: "invalid thread id".to_string(),
            })?,
            driver: self.driver.clone(),
            instance_id: self.instance_id.clone(),
            native_thread_id: Some(format!("native-{}", input.thread_id)),
            native_storage_root: None,
        })
    }

    async fn start_turn(&self, input: StartTurnRequest) -> Result<(), ProviderError> {
        self.permission_requests
            .lock()
            .expect("lock")
            .push(input.permission_mode);
        let provider_turn_id =
            ProviderTurnId::parse(format!("provider-turn-{}", input.turn_id)).ok();
        let mut events = vec![ProviderEvent::TurnStarted {
            thread_id: input.thread_id.clone(),
            turn_id: input.turn_id.clone(),
            provider_turn_id: provider_turn_id.clone(),
            model: Some(input.model_selection.model.clone()),
        }];
        for event in &self.injected_events {
            events.push(event.clone());
        }
        if !self.text.is_empty() {
            events.push(ProviderEvent::TextDelta {
                thread_id: input.thread_id.clone(),
                turn_id: input.turn_id.clone(),
                item_id: None,
                message_id: None,
                delta: self.text.clone(),
            });
            events.push(ProviderEvent::TextCompleted {
                thread_id: input.thread_id.clone(),
                turn_id: input.turn_id.clone(),
                item_id: None,
                message_id: None,
                full_text: self.text.clone(),
            });
        }
        if let Some(usage) = self.usage.clone() {
            events.push(ProviderEvent::TurnUsageReported {
                thread_id: input.thread_id.clone(),
                turn_id: input.turn_id.clone(),
                usage,
            });
        }
        if let Some(limits) = self.usage_limits.clone() {
            events.push(ProviderEvent::UsageLimitsUpdated {
                instance_id: self.instance_id.clone(),
                limits,
            });
        }
        events.push(ProviderEvent::TurnTerminal {
            thread_id: input.thread_id,
            turn_id: input.turn_id,
            provider_turn_id,
            status: self.terminal.0,
            error: self.terminal.1.clone(),
            prompt_dropped: false,
            thread_reusable: self.terminal.0 == TurnTerminalStatus::Completed,
        });
        for event in events {
            let _ = self.events.send(event);
        }
        Ok(())
    }

    async fn steer_turn(&self, _input: SteerTurnRequest) -> Result<(), ProviderError> {
        Ok(())
    }

    async fn interrupt_turn(&self, _input: InterruptTurnRequest) -> Result<(), ProviderError> {
        self.interrupts.fetch_add(1, Ordering::SeqCst);
        self.teardown_order.lock().expect("lock").push("cancel");
        Ok(())
    }

    async fn respond_runtime_request(
        &self,
        input: RuntimeRequestResponse,
    ) -> Result<(), ProviderError> {
        self.runtime_request_responses
            .lock()
            .expect("lock")
            .push(input);
        Ok(())
    }

    async fn rollback_thread(
        &self,
        _input: RollbackThreadRequest,
    ) -> Result<ProviderThreadSnapshot, ProviderError> {
        Err(ProviderError::UnsupportedCapability {
            capability: "rollback".to_string(),
            message: "fake does not support rollback".to_string(),
        })
    }

    async fn fork_thread(
        &self,
        _input: ForkThreadRequest,
    ) -> Result<ProviderThreadBinding, ProviderError> {
        Err(ProviderError::UnsupportedCapability {
            capability: "fork".to_string(),
            message: "fake does not support fork".to_string(),
        })
    }

    async fn read_thread_snapshot(
        &self,
        provider_thread_id: &ProviderThreadId,
    ) -> Result<ProviderThreadSnapshot, ProviderError> {
        Ok(ProviderThreadSnapshot {
            binding: ProviderThreadBinding {
                provider_thread_id: provider_thread_id.clone(),
                driver: self.driver.clone(),
                instance_id: self.instance_id.clone(),
                native_thread_id: None,
                native_storage_root: None,
            },
            messages: self.snapshot_messages.clone(),
            pending_requests: Vec::new(),
        })
    }

    async fn delete_session(&self) -> Result<bool, ProviderError> {
        self.teardown_order.lock().expect("lock").push("delete");
        Ok(self.delete_supported)
    }

    async fn wait_for_process_exit(&self, _timeout: Duration) -> bool {
        self.teardown_order.lock().expect("lock").push("wait");
        true
    }

    async fn close(&self) -> Result<(), ProviderError> {
        self.teardown_order.lock().expect("lock").push("close");
        if self.close_wedges {
            // A wedged agent: the call is recorded but never answers.
            std::future::pending::<()>().await;
        }
        self.closed.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

fn capabilities() -> ProviderCapabilities {
    ProviderCapabilities {
        supports_streaming: true,
        supports_text_generation: true,
        supports_usage_query: true,
        supports_turn_token_usage: true,
        // The double really does answer a turn without persisting anything and really does
        // keep a native thread across turns, so it may advertise both.
        supports_ephemeral_session: true,
        supports_agent_session: true,
        supports_native_resume: true,
        supports_mcp_tools: true,
        ..ProviderCapabilities::default()
    }
}

/// Owns a temporary control-plane sandbox and the service wired to it.
pub struct TestService {
    pub dir: tempfile::TempDir,
    pub service: ProviderService,
    pub anchors: PathAnchors,
    pub paths: ControlPlanePaths,
}

impl TestService {
    pub async fn new() -> Self {
        Self::with_adapter(None).await
    }

    pub async fn with_adapter(adapter: Option<Arc<FakeAdapter>>) -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        let paths = ControlPlanePaths::rooted_at(dir.path().join("home"));
        let anchors = sandbox_anchors(dir.path());
        let service = ProviderService::open(ProviderServiceOptions {
            paths: Some(paths.clone()),
            anchors: Some(anchors.clone()),
            manifest_cache_path: Some(dir.path().join("no-manifest-cache.json")),
            ..ProviderServiceOptions::default()
        })
        .await
        .expect("service opens");
        if let Some(adapter) = adapter {
            service.register_adapter(adapter);
        }
        Self {
            dir,
            service,
            anchors,
            paths,
        }
    }

    /// Builds a sandboxed service with an injected managed-stream port.
    pub async fn with_managed_stream_port(
        port: Arc<dyn agent_contracts::ManagedConversationStreamPort>,
    ) -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        let paths = ControlPlanePaths::rooted_at(dir.path().join("home"));
        let anchors = sandbox_anchors(dir.path());
        let service = ProviderService::open(ProviderServiceOptions {
            paths: Some(paths.clone()),
            anchors: Some(anchors.clone()),
            manifest_cache_path: Some(dir.path().join("no-manifest-cache.json")),
            managed_stream_port: Some(port),
            ..ProviderServiceOptions::default()
        })
        .await
        .expect("service opens");
        Self {
            dir,
            service,
            anchors,
            paths,
        }
    }

    pub async fn register_adapter(&self, adapter: Arc<FakeAdapter>) {
        self.service.register_adapter(adapter);
    }

    pub fn instance_config(&self, id: &str, driver: DriverKind) -> ProviderInstanceConfig {
        let mut config = ProviderInstanceConfig::new(
            ProviderInstanceId::parse(id).expect("valid instance id"),
            driver,
        );
        config.display_name = Some(id.to_string());
        config
    }

    pub async fn create_instance(
        &self,
        id: &str,
        driver: DriverKind,
    ) -> crate::domain::ProviderInstanceRecord {
        self.service
            .create_instance(self.instance_config(id, driver), None)
            .await
            .expect("instance created")
    }
}

pub fn sandbox_anchors(root: &std::path::Path) -> PathAnchors {
    PathAnchors::rooted(
        root.join("user"),
        root.join("config"),
        root.join("local-data"),
        root.join("data"),
        root.join("cache"),
    )
}

pub fn model(slug: &str) -> ModelDescriptor {
    ModelDescriptor::simple(slug, slug)
}

pub fn usage_snapshot(windows: Vec<agent_contracts::UsageLimitWindow>) -> UsageLimitsSnapshot {
    UsageLimitsSnapshot {
        checked_at: Utc::now(),
        windows,
        zero_spend_cap: None,
        unavailable_reason: None,
        unavailable_message: None,
        plan_label: None,
    }
}

pub fn window(
    id: &str,
    kind: agent_contracts::UsageWindowKind,
    used_percent: f64,
    reset_in: Option<Duration>,
) -> agent_contracts::UsageLimitWindow {
    agent_contracts::UsageLimitWindow {
        id: id.to_string(),
        kind,
        label: id.to_string(),
        model_ids: Vec::new(),
        used_percent,
        resets_at: reset_in
            .map(|duration| Utc::now() + chrono::Duration::from_std(duration).expect("duration")),
        window_duration_mins: Some(300),
    }
}

/// Builds a default execution request for bridge tests.
pub fn execution_request(
    target: agent_contracts::AgentExecutionTarget,
    prompt: &str,
) -> agent_contracts::AgentExecutionRequest {
    agent_contracts::AgentExecutionRequest {
        execution_id: format!("exec-{}", uuid::Uuid::new_v4()),
        target,
        purpose: agent_contracts::AgentExecutionPurpose::Translation,
        mode: agent_contracts::AgentExecutionMode::OneShot,
        prompt: prompt.to_string(),
        structured_input: None,
        limits: agent_contracts::AgentExecutionLimits::default(),
        recall_tools: None,
        extra_env: Default::default(),
        approval_hook: None,
        cancellation: agent_contracts::ExecutionCancellation::new(),
        observer: None,
    }
}

// ---- ACP registry mock HTTP server ----------------------------------------
//
// `plugin_manager`'s mock server lives behind its own `cfg(test)`, so it is not
// reachable from this crate's tests. This is a minimal loopback HTTP/1.1 server
// good enough to exercise the registry client's `200`/`304`/offline paths.

use std::net::SocketAddr;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// A request observed by [`MockRegistryServer`].
#[derive(Clone, Debug)]
pub struct MockRegistryRequest {
    pub path: String,
    pub if_none_match: Option<String>,
}

impl MockRegistryRequest {
    /// Whether the request carries an `If-None-Match` validator.
    pub fn is_conditional(&self) -> bool {
        self.if_none_match.is_some()
    }
}

/// Reply chosen by the handler for one request.
pub enum MockRegistryReply {
    /// `200` with a body and optional `ETag`.
    Document { body: Vec<u8>, etag: Option<String> },
    /// Bodyless `304 Not Modified`.
    NotModified,
    /// Arbitrary non-success status.
    Status(u16),
}

impl MockRegistryReply {
    /// `200` with an `ETag`.
    pub fn document(body: impl Into<Vec<u8>>, etag: impl Into<String>) -> Self {
        Self::Document {
            body: body.into(),
            etag: Some(etag.into()),
        }
    }
}

/// Loopback HTTP server that feeds registry responses and records requests.
pub struct MockRegistryServer {
    addr: SocketAddr,
    requests: Arc<Mutex<Vec<MockRegistryRequest>>>,
    task: tokio::task::JoinHandle<()>,
}

impl MockRegistryServer {
    /// Starts the server with `handler` deciding each reply.
    pub async fn start<F>(handler: F) -> Self
    where
        F: Fn(&MockRegistryRequest) -> MockRegistryReply + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind mock");
        let addr = listener.local_addr().expect("mock addr");
        let requests = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&requests);
        let handler = Arc::new(handler);
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let handler = Arc::clone(&handler);
                let recorded = Arc::clone(&recorded);
                tokio::spawn(async move {
                    let Some(request) = read_mock_request(&mut stream).await else {
                        return;
                    };
                    recorded.lock().expect("lock").push(request.clone());
                    let reply = handler(&request);
                    let _ = stream.write_all(&render_reply(&reply)).await;
                    let _ = stream.flush().await;
                });
            }
        });
        Self {
            addr,
            requests,
            task,
        }
    }

    /// Builds a URL for `path` on this server.
    pub fn url(&self, path: &str) -> String {
        format!("http://{}/{path}", self.addr)
    }

    /// Number of requests handled so far.
    pub fn request_count(&self) -> usize {
        self.requests.lock().expect("lock").len()
    }

    /// Snapshot of the requests handled so far.
    pub fn requests(&self) -> Vec<MockRegistryRequest> {
        self.requests.lock().expect("lock").clone()
    }
}

impl Drop for MockRegistryServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// A URL whose port was released, guaranteeing a connection refusal.
pub async fn unreachable_registry_url() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    drop(listener);
    format!("http://{addr}/registry.json")
}

async fn read_mock_request(stream: &mut TcpStream) -> Option<MockRegistryRequest> {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        let read = stream.read(&mut chunk).await.ok()?;
        if read == 0 {
            return None;
        }
        buffer.extend_from_slice(&chunk[..read]);
        if buffer.windows(4).any(|window| window == b"\r\n\r\n") {
            break;
        }
        if buffer.len() > 64 * 1024 {
            return None;
        }
    }
    let text = String::from_utf8_lossy(&buffer);
    let mut lines = text.split("\r\n");
    let path = lines
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .unwrap_or("/")
        .to_string();
    let mut if_none_match = None;
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("if-none-match") {
                if_none_match = Some(value.trim().to_string());
            }
        }
    }
    Some(MockRegistryRequest {
        path,
        if_none_match,
    })
}

fn render_reply(reply: &MockRegistryReply) -> Vec<u8> {
    match reply {
        MockRegistryReply::Document { body, etag } => {
            let mut head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n",
                body.len()
            );
            if let Some(etag) = etag {
                head.push_str(&format!("ETag: {etag}\r\n"));
            }
            head.push_str("\r\n");
            let mut out = head.into_bytes();
            out.extend_from_slice(body);
            out
        }
        MockRegistryReply::NotModified => {
            b"HTTP/1.1 304 Not Modified\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
        }
        MockRegistryReply::Status(code) => {
            format!("HTTP/1.1 {code} Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .into_bytes()
        }
    }
}
