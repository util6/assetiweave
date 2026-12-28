use std::{
    collections::BTreeMap,
    fmt,
    future::Future,
    pin::Pin,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    task::{Context, Poll, Waker},
};

use async_trait::async_trait;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{
    error::ProviderError,
    events::{ApprovalDecision, ProviderEvent, TurnUsage},
    extensions::StorageLayout,
    ids::{DriverKind, FailoverPoolId, ProviderInstanceId},
    inference::{InferenceInput, InferenceStopReason, StructuredOutputMode},
    provider::{is_valid_env_var_name, ModelDescriptor, ProviderCapabilities, UsageWindowKind},
};

/// Upper bound on prompt size accepted by [`AgentExecutionRequest::validate`].
pub const MAX_EXECUTION_PROMPT_BYTES: usize = 1_000_000;

/// Purpose of a narrow-port AI execution from `asset_core` consumers.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentExecutionPurpose {
    Translation,
    PromptOptimization,
    ExternalInference,
    SessionMemory,
    MemoryGeneration,
    ProjectMemory,
    GlobalMemory,
    Recall,
    ConnectionTest,
    ModelDiscovery,
}

impl AgentExecutionPurpose {
    /// Stable machine-readable identifier, safe to persist and to show in diagnostics.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Translation => "translation",
            Self::PromptOptimization => "prompt_optimization",
            Self::ExternalInference => "external_inference",
            Self::SessionMemory => "session_memory",
            Self::MemoryGeneration => "memory_generation",
            Self::ProjectMemory => "project_memory",
            Self::GlobalMemory => "global_memory",
            Self::Recall => "recall",
            Self::ConnectionTest => "connection_test",
            Self::ModelDiscovery => "model_discovery",
        }
    }

    /// Returns true if this execution belongs to the Memory pipeline or Recall.
    pub const fn is_memory_work(self) -> bool {
        matches!(
            self,
            Self::SessionMemory
                | Self::MemoryGeneration
                | Self::ProjectMemory
                | Self::GlobalMemory
                | Self::Recall
        )
    }
}

/// Extensible routing target reserving a future failover-pool seam without breaking callers.
#[derive(Clone, Debug, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum ExecutionRouteTarget {
    SingleInstance(ProviderInstanceId),
    FailoverPool(FailoverPoolId),
}

/// Target selection for [`AgentExecutionPort`], supporting both instance-scoped routing and legacy `agent_id` fallback.
#[derive(Clone, Debug, Default, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct AgentExecutionTarget {
    /// Preferred multi-account instance identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_instance_id: Option<ProviderInstanceId>,
    /// Legacy single-instance agent identifier kept for backwards-compatible fallback routing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy_agent_id: Option<String>,
    /// Optional extensible route target (supports single instance today and pool seam for future B2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route_target: Option<ExecutionRouteTarget>,
    /// Optional model override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

impl AgentExecutionTarget {
    /// Targets a specific multi-account [`ProviderInstanceId`].
    pub fn for_instance(instance_id: ProviderInstanceId) -> Self {
        Self {
            provider_instance_id: Some(instance_id.clone()),
            legacy_agent_id: None,
            route_target: Some(ExecutionRouteTarget::SingleInstance(instance_id)),
            model: None,
        }
    }

    /// Targets an explicit [`ExecutionRouteTarget`].
    pub fn for_route(route_target: ExecutionRouteTarget) -> Self {
        let provider_instance_id = match &route_target {
            ExecutionRouteTarget::SingleInstance(id) => Some(id.clone()),
            ExecutionRouteTarget::FailoverPool(_) => None,
        };
        Self {
            provider_instance_id,
            legacy_agent_id: None,
            route_target: Some(route_target),
            model: None,
        }
    }

    /// Targets a legacy `agent_id`, populating `provider_instance_id` automatically when it is a valid slug.
    pub fn for_legacy_agent(agent_id: impl Into<String>) -> Self {
        let raw = agent_id.into();
        let trimmed = raw.trim().to_string();
        let provider_instance_id = ProviderInstanceId::parse(&trimmed).ok();
        let route_target = provider_instance_id
            .clone()
            .map(ExecutionRouteTarget::SingleInstance);
        Self {
            provider_instance_id,
            legacy_agent_id: (!trimmed.is_empty()).then_some(trimmed),
            route_target,
            model: None,
        }
    }

    /// Attaches an optional model override.
    pub fn with_model(mut self, model: Option<String>) -> Self {
        self.model = model
            .map(|m| m.trim().to_string())
            .filter(|m| !m.is_empty());
        self
    }

    /// Returns the preferred string identifier (`route_target` / `provider_instance_id` first, then `legacy_agent_id`).
    pub fn preferred_target_id(&self) -> Option<&str> {
        match &self.route_target {
            Some(ExecutionRouteTarget::SingleInstance(id)) => Some(id.as_str()),
            Some(ExecutionRouteTarget::FailoverPool(id)) => Some(id.as_str()),
            None => self
                .provider_instance_id
                .as_ref()
                .map(ProviderInstanceId::as_str)
                .or(self.legacy_agent_id.as_deref()),
        }
    }
}

/// Session lifecycle mode requested through [`AgentExecutionPort`].
#[derive(Clone, Debug, Default, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum AgentExecutionMode {
    #[default]
    OneShot,
    /// Task-scoped traceless multi-turn session: reuses one ephemeral ACP session
    /// across turns inside a single task/batch, then tears it down unconditionally.
    ScopedEphemeral {
        scope_key: String,
    },
    Persistent {
        context_key: String,
        #[serde(default)]
        replay: bool,
        #[serde(default)]
        restore_only: bool,
    },
}

/// Optional runtime hook allowing controlled exploratory tasks to decide approvals.
///
/// When absent on ephemeral executions (`OneShot` / `ScopedEphemeral`), the bridge keeps
/// the strict fail-closed no-tool lock.
#[async_trait]
pub trait AgentExecutionApprovalHook: Send + Sync {
    async fn decide_approval(&self, event: &ProviderEvent) -> Option<ApprovalDecision>;
}

/// Read-only Recall MCP scope forwarded to Recall executions.
#[derive(Clone, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct AgentRecallToolScope {
    pub recall_session_id: String,
    pub database_path: String,
}

impl fmt::Debug for AgentRecallToolScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AgentRecallToolScope")
            .field("recall_session_id", &self.recall_session_id)
            .field("database_path", &"<redacted>")
            .finish()
    }
}

/// Execution timeout and output byte limits.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct AgentExecutionLimits {
    pub total_timeout_ms: u64,
    pub text_bytes: usize,
}

impl Default for AgentExecutionLimits {
    fn default() -> Self {
        Self {
            total_timeout_ms: 86_400_000,
            text_bytes: 1024 * 1024,
        }
    }
}

/// Execution phase reported to [`AgentExecutionObserver`].
#[derive(Clone, Copy, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentExecutionPhase {
    Queued,
    Resolving,
    Spawning,
    Initializing,
    CreatingSession,
    Configuring,
    Prompting,
    Cancelling,
    Closing,
    CleaningUp,
}

/// Summary of child-process and workspace cleanup after an execution completes.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct AgentExecutionCleanup {
    pub process_reaped: bool,
    pub workspace_removed: bool,
    pub failure_count: usize,
    pub session_closed: Option<bool>,
    pub session_deleted: Option<bool>,
    /// Native session/thread identifier owned by the upstream agent, when one was created.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_session_id: Option<String>,
}

/// Zero-Tokio cooperative cancellation token shared across [`AgentExecutionPort`].
#[derive(Clone, Default)]
pub struct ExecutionCancellation {
    inner: Arc<CancelInner>,
}

#[derive(Default)]
struct CancelInner {
    cancelled: AtomicBool,
    wakers: Mutex<Vec<Waker>>,
}

impl ExecutionCancellation {
    /// Creates a new uncancelled token.
    pub fn new() -> Self {
        Self::default()
    }

    /// Marks the token as cancelled and wakes all awaiting futures.
    pub fn cancel(&self) {
        if !self.inner.cancelled.swap(true, Ordering::AcqRel) {
            if let Ok(mut wakers) = self.inner.wakers.lock() {
                for waker in wakers.drain(..) {
                    waker.wake();
                }
            }
        }
    }

    /// Returns true once [`Self::cancel`] has been called.
    pub fn is_cancelled(&self) -> bool {
        self.inner.cancelled.load(Ordering::Acquire)
    }

    /// Asynchronously waits until [`Self::cancel`] is triggered.
    pub fn cancelled(&self) -> CancelledFuture {
        CancelledFuture {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl fmt::Debug for ExecutionCancellation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExecutionCancellation")
            .field("cancelled", &self.is_cancelled())
            .finish()
    }
}

/// Future resolved when an [`ExecutionCancellation`] transitions to cancelled.
pub struct CancelledFuture {
    inner: Arc<CancelInner>,
}

impl Future for CancelledFuture {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        if self.inner.cancelled.load(Ordering::Acquire) {
            return Poll::Ready(());
        }
        if let Ok(mut wakers) = self.inner.wakers.lock() {
            // Re-check under the mutex so a concurrent cancel() cannot miss this waker.
            if self.inner.cancelled.load(Ordering::Acquire) {
                return Poll::Ready(());
            }
            wakers.push(cx.waker().clone());
        } else if self.inner.cancelled.load(Ordering::Acquire) {
            return Poll::Ready(());
        }
        Poll::Pending
    }
}

/// Optional observer notified of phase transitions, streaming [`ProviderEvent`]s, and cleanup.
pub trait AgentExecutionObserver: Send + Sync {
    fn on_phase(&self, _phase: AgentExecutionPhase) {}
    fn on_event(&self, _event: &ProviderEvent) {}
    fn on_cleanup(&self, _cleanup: AgentExecutionCleanup) {}
}

/// Request accepted by [`AgentExecutionPort::execute`].
#[derive(Clone)]
pub struct AgentExecutionRequest {
    pub execution_id: String,
    pub target: AgentExecutionTarget,
    pub purpose: AgentExecutionPurpose,
    pub mode: AgentExecutionMode,
    pub prompt: String,
    /// Optional structured inference payload shared with [`crate::inference::InferenceRequest`].
    pub structured_input: Option<InferenceInput>,
    pub limits: AgentExecutionLimits,
    pub recall_tools: Option<AgentRecallToolScope>,
    /// Runtime-only environment variables injected in memory for subprocess spawn (never persisted
    /// or printed in `Debug`). Used by controlled `aiwc` policy-token injection.
    pub extra_env: BTreeMap<String, String>,
    /// Optional approval hook for controlled exploratory executions.
    pub approval_hook: Option<Arc<dyn AgentExecutionApprovalHook>>,
    pub cancellation: ExecutionCancellation,
    pub observer: Option<Arc<dyn AgentExecutionObserver>>,
}

impl AgentExecutionRequest {
    /// Validates request invariants without performing I/O.
    pub fn validate(&self) -> Result<(), AgentExecutionPortError> {
        if self.target.preferred_target_id().is_none() {
            return Err(AgentExecutionPortError::InvalidRequest {
                message: "execution target requires provider_instance_id or legacy_agent_id"
                    .to_string(),
            });
        }
        let restore_only = match &self.mode {
            AgentExecutionMode::OneShot => false,
            AgentExecutionMode::ScopedEphemeral { scope_key } => {
                if scope_key.trim().is_empty() {
                    return Err(AgentExecutionPortError::InvalidRequest {
                        message: "scoped_ephemeral execution requires a non-empty scope key"
                            .to_string(),
                    });
                }
                false
            }
            AgentExecutionMode::Persistent {
                context_key,
                replay,
                restore_only,
            } => {
                if context_key.trim().is_empty() {
                    return Err(AgentExecutionPortError::InvalidRequest {
                        message: "persistent execution requires a non-empty context key"
                            .to_string(),
                    });
                }
                if *replay && *restore_only {
                    return Err(AgentExecutionPortError::InvalidRequest {
                        message: "replay and restore_only cannot both be enabled".to_string(),
                    });
                }
                *restore_only
            }
        };
        for (name, value) in &self.extra_env {
            if !is_valid_env_var_name(name) {
                return Err(AgentExecutionPortError::InvalidRequest {
                    message: format!("extra_env key '{name}' is not a valid env identifier"),
                });
            }
            if value.contains('\0') {
                return Err(AgentExecutionPortError::InvalidRequest {
                    message: format!("extra_env value for '{name}' contains NUL"),
                });
            }
        }
        if matches!(self.purpose, AgentExecutionPurpose::Recall) && self.recall_tools.is_none() {
            return Err(AgentExecutionPortError::RecallToolsUnavailable {
                message: "Recall execution requires read-only Recall tools".to_string(),
            });
        }
        if !matches!(self.purpose, AgentExecutionPurpose::Recall) && self.recall_tools.is_some() {
            return Err(AgentExecutionPortError::InvalidRequest {
                message: "recall_tools may only be provided for Recall executions".to_string(),
            });
        }
        if !restore_only {
            let trimmed = self.prompt.trim();
            let has_structured_messages = self
                .structured_input
                .as_ref()
                .is_some_and(|input| !input.messages.is_empty());
            if trimmed.is_empty() && !has_structured_messages {
                return Err(AgentExecutionPortError::InvalidRequest {
                    message: "AI prompt is empty".to_string(),
                });
            }
            if trimmed.len() > MAX_EXECUTION_PROMPT_BYTES {
                return Err(AgentExecutionPortError::InvalidRequest {
                    message: format!("AI prompt exceeds {MAX_EXECUTION_PROMPT_BYTES} bytes"),
                });
            }
        }
        if let Some(model) = self.target.model.as_deref() {
            let trimmed = model.trim();
            if trimmed.len() > 120 || trimmed.contains(['\n', '\r', '\0']) {
                return Err(AgentExecutionPortError::InvalidRequest {
                    message: "AI model is invalid".to_string(),
                });
            }
        }
        Ok(())
    }
}

impl fmt::Debug for AgentExecutionRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AgentExecutionRequest")
            .field("execution_id", &self.execution_id)
            .field("target", &self.target)
            .field("purpose", &self.purpose)
            .field("mode", &self.mode)
            .field("prompt", &"<redacted>")
            .field("structured_input", &self.structured_input)
            .field("limits", &self.limits)
            .field("recall_tools", &self.recall_tools)
            .field("extra_env_keys", &self.extra_env.keys().collect::<Vec<_>>())
            .field("has_approval_hook", &self.approval_hook.is_some())
            .field("cancellation", &self.cancellation)
            .finish()
    }
}

/// Output returned by [`AgentExecutionPort::execute`].
#[derive(Clone, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct AgentExecutionResponse {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_instance_id: Option<ProviderInstanceId>,
    pub resolved_agent_id: String,
    pub protocol: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested_model: Option<String>,
    pub elapsed_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replay_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<TurnUsage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<InferenceStopReason>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structured_output_mode: Option<StructuredOutputMode>,
}

impl fmt::Debug for AgentExecutionResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AgentExecutionResponse")
            .field("text", &"<redacted>")
            .field("resolved_instance_id", &self.resolved_instance_id)
            .field("resolved_agent_id", &self.resolved_agent_id)
            .field("protocol", &self.protocol)
            .field("elapsed_ms", &self.elapsed_ms)
            .field("stop_reason", &self.stop_reason)
            .field("structured_output_mode", &self.structured_output_mode)
            .finish()
    }
}

/// Lightweight availability snapshot returned by [`AgentExecutionPort::check_availability_cached`].
#[derive(Clone, Debug, Default, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct AgentAvailabilitySnapshot {
    pub target_id: String,
    pub available: bool,
    pub installed: bool,
    pub connected: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Lightweight target descriptor used for action fallback resolution.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct AgentTargetSummary {
    pub target_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_instance_id: Option<ProviderInstanceId>,
    pub display_name: String,
    pub available: bool,
}

/// Compact quota digest attached to one binding candidate.
///
/// Deliberately **not** the whole per-account usage-source shape: the binding read
/// model only needs the single tightest window so a picker can show「还剩多少」without dragging
/// every window, balance and refresh policy across the process boundary.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct AgentBindingQuotaSummary {
    /// Human-facing window label reported by the driver.
    pub label: String,
    /// Window classification (`session` / `weekly` / `monthly` / `other`).
    pub kind: UsageWindowKind,
    /// Whole-number percentage of the window already consumed.
    pub used_percent: u8,
    /// Whole-number percentage of the window still available.
    pub remaining_percent: u8,
}

/// One control-plane instance together with the capability snapshot a binding may be
/// gated against.
///
/// This is the read model behind the「AI 业务绑定」view: the frontend must never decide
/// admission from a driver or runtime name, so the backend hands it the exact
/// [`ProviderCapabilities`] — probe state included — the gate was computed from.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct AgentBindingCandidate {
    pub target_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_instance_id: Option<ProviderInstanceId>,
    pub display_name: String,
    /// Engine family this instance belongs to. Display grouping only — never a gate.
    pub driver: DriverKind,
    /// Account identity label (email, workspace, or profile subject).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_identifier: Option<String>,
    /// Directory isolation layout the instance was created with.
    pub storage_layout: StorageLayout,
    /// Free-text subscription / plan tag.
    ///
    /// Pure display: it is never a closed enum and must never gate a model, a quota or a
    /// capability.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_label: Option<String>,
    /// True when this instance is the resolved default account of its driver.
    pub is_default_for_driver: bool,
    /// Tightest cached quota window, when the control plane has one. Pure cache read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quota_summary: Option<AgentBindingQuotaSummary>,
    /// The instance is enabled by the user.
    pub enabled: bool,
    /// The instance is installed and reachable right now.
    pub available: bool,
    /// The control plane holds no positive evidence that this instance is disconnected.
    ///
    /// `false` means the instance explicitly reported itself unauthenticated (signed out,
    /// missing sign-in). An unobserved instance stays `true` here and is excluded by
    /// [`Self::available`] plus the capability probe state instead.
    pub connected: bool,
    /// Canonical 5-state connectivity verdict derived from the control-plane status snapshot.
    #[serde(default)]
    pub connectivity_status: crate::connectivity::ConnectivityStatus,
    /// Structured error code from the latest snapshot, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    /// Human-readable diagnostic message from the latest snapshot, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
    /// True when `models` reflects retained historical cache rather than the latest refresh.
    #[serde(default)]
    pub models_retained: bool,
    /// Active or recorded rate-limit cooldown expiry timestamp.
    #[schemars(with = "Option<String>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooldown_until: Option<chrono::DateTime<chrono::Utc>>,
    #[serde(default)]
    pub capabilities: ProviderCapabilities,
    /// Model list with the instance's favourite-pinning and hidden filtering already applied.
    #[serde(default)]
    pub models: Vec<ModelDescriptor>,
    /// The instance's configured default model, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_model: Option<String>,
}

/// Structured error view returned across `asset_core` boundaries.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentExecutionErrorView {
    pub code: String,
    pub message: String,
    pub retryable: bool,
}

/// Errors emitted by [`AgentExecutionPort`].
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize, Error)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AgentExecutionPortError {
    #[error("{0}")]
    Provider(#[from] ProviderError),
    #[error("{message}")]
    InvalidRequest { message: String },
    #[error("target agent '{target}' was not found or is not ready")]
    AgentNotFound { target: String },
    /// The resolved instance does not satisfy the capabilities this business workload requires.
    ///
    /// `missing` carries the machine-readable capability ids that were actually denied;
    /// `unconfirmed` marks the distinct case where nothing was denied but the capability
    /// snapshot was never observed, so the reason is「尚未探活确认」rather than「实测不支持」.
    #[error("{}", unsupported_capability_message(purpose, missing, *unconfirmed))]
    UnsupportedCapability {
        purpose: String,
        #[serde(default)]
        missing: Vec<String>,
        #[serde(default)]
        unconfirmed: bool,
    },
    #[error("{message}")]
    ResumeUnavailable { message: String },
    #[error("{message}")]
    RecallToolsUnavailable { message: String },
    #[error("{message}")]
    Cancelled { message: String },
    #[error("{message}")]
    Timeout { message: String },
    #[error("{message}")]
    EmptyOutput { message: String },
    #[error("output exceeded limit of {limit} bytes")]
    OutputLimit { limit: usize },
    #[error("{message}")]
    ExecutionFailed {
        code: String,
        message: String,
        #[serde(default)]
        retryable: bool,
    },
}

impl AgentExecutionPortError {
    /// Returns a stable machine-readable error code.
    pub fn code(&self) -> &str {
        match self {
            Self::Provider(err) => err.error_code(),
            Self::InvalidRequest { .. } => "invalid_request",
            Self::AgentNotFound { .. } => "agent_not_found",
            Self::UnsupportedCapability { .. } => "unsupported_capability",
            Self::ResumeUnavailable { .. } => "resume_unavailable",
            Self::RecallToolsUnavailable { .. } => "recall_tools_unavailable",
            Self::Cancelled { .. } => "cancelled",
            Self::Timeout { .. } => "timeout",
            Self::EmptyOutput { .. } => "empty_output",
            Self::OutputLimit { .. } => "output_limit",
            Self::ExecutionFailed { code, .. } => code.as_str(),
        }
    }

    /// Returns true if retrying may succeed.
    pub fn retryable(&self) -> bool {
        match self {
            Self::Provider(err) => err.is_retryable(),
            Self::Timeout { .. } => true,
            Self::ExecutionFailed { retryable, .. } => *retryable,
            Self::InvalidRequest { .. }
            | Self::AgentNotFound { .. }
            | Self::UnsupportedCapability { .. }
            | Self::ResumeUnavailable { .. }
            | Self::RecallToolsUnavailable { .. }
            | Self::Cancelled { .. }
            | Self::EmptyOutput { .. }
            | Self::OutputLimit { .. } => false,
        }
    }

    /// Projects this error into [`AgentExecutionErrorView`].
    pub fn to_view(&self) -> AgentExecutionErrorView {
        AgentExecutionErrorView {
            code: self.code().to_string(),
            message: self.to_string(),
            retryable: self.retryable(),
        }
    }
}

/// Renders the [`AgentExecutionPortError::UnsupportedCapability`] message.
///
/// The unconfirmed case has no missing capability to name, so it says so explicitly instead
/// of rendering an empty list that would read like "nothing is wrong".
fn unsupported_capability_message(purpose: &str, missing: &[String], unconfirmed: bool) -> String {
    if unconfirmed {
        return format!(
            "capabilities for purpose '{purpose}' are not yet confirmed by a capability probe"
        );
    }
    format!(
        "purpose '{purpose}' requires capabilities this agent does not provide: {}",
        missing.join(", ")
    )
}

/// Narrow capability port through which `asset_core` consumers invoke external AI execution.
///
/// `asset_core` depends solely on this trait and never on `agent_providers` or `agent_orchestrator`.
#[async_trait]
pub trait AgentExecutionPort: Send + Sync {
    /// Executes a card translation, prompt optimization, memory extraction, or recall turn.
    async fn execute(
        &self,
        request: AgentExecutionRequest,
    ) -> Result<AgentExecutionResponse, AgentExecutionPortError>;

    /// Returns cached availability without spawning child processes.
    fn check_availability_cached(
        &self,
        target: &AgentExecutionTarget,
    ) -> AgentAvailabilitySnapshot {
        let target_id = target.preferred_target_id().unwrap_or_default().to_string();
        AgentAvailabilitySnapshot {
            target_id,
            available: false,
            installed: false,
            connected: false,
            version: None,
            error_code: Some("agent_not_found".to_string()),
            error: Some("The selected AI agent is not registered.".to_string()),
        }
    }

    /// Returns cached or synchronous model descriptors without starting heavy sessions.
    fn discover_models_cached(
        &self,
        _target: &AgentExecutionTarget,
    ) -> Result<Vec<ModelDescriptor>, AgentExecutionPortError> {
        Ok(Vec::new())
    }

    /// Performs an explicit connection check (defaults to cached availability).
    async fn check_connection(&self, target: &AgentExecutionTarget) -> AgentAvailabilitySnapshot {
        self.check_availability_cached(target)
    }

    /// Discovers models asynchronously (defaults to cached discovery).
    async fn discover_models(
        &self,
        target: &AgentExecutionTarget,
    ) -> Result<Vec<ModelDescriptor>, AgentExecutionPortError> {
        self.discover_models_cached(target)
    }

    /// Lists known execution targets for fallback resolution.
    fn list_available_targets(&self) -> Vec<AgentTargetSummary> {
        Vec::new()
    }

    /// Lists every control-plane instance with the capability snapshot a business binding
    /// is gated against.
    ///
    /// The default is empty: a port that cannot answer must never be read as "no instance
    /// satisfies the gate", it must be read as "nothing is known", and every slot then
    /// reports a repair reason rather than silently picking another instance.
    async fn list_binding_candidates(&self) -> Vec<AgentBindingCandidate> {
        Vec::new()
    }

    /// Explicitly closes and tears down a task-scoped ephemeral session created under `scope_key`.
    async fn close_scoped_ephemeral(
        &self,
        _scope_key: &str,
    ) -> Result<Option<AgentExecutionCleanup>, AgentExecutionPortError> {
        Ok(None)
    }

    /// Best-effort synchronous teardown trigger used by [`ScopedEphemeralGuard::drop`].
    fn drop_scoped_ephemeral(&self, _scope_key: &str) {}

    /// Signals cancellation for all in-flight executions on shutdown.
    fn cancel_all(&self) {}
}

/// Zero-Tokio RAII lease ensuring a [`AgentExecutionMode::ScopedEphemeral`] session is always
/// torn down on success, error, or early drop.
pub struct ScopedEphemeralGuard {
    port: Arc<dyn AgentExecutionPort>,
    scope_key: String,
    closed: AtomicBool,
}

impl ScopedEphemeralGuard {
    pub fn new(port: Arc<dyn AgentExecutionPort>, scope_key: impl Into<String>) -> Self {
        Self {
            port,
            scope_key: scope_key.into(),
            closed: AtomicBool::new(false),
        }
    }

    pub fn scope_key(&self) -> &str {
        &self.scope_key
    }

    pub fn mode(&self) -> AgentExecutionMode {
        AgentExecutionMode::ScopedEphemeral {
            scope_key: self.scope_key.clone(),
        }
    }

    /// Explicitly awaits full session teardown and scratch-workspace cleanup.
    pub async fn close(self) -> Result<Option<AgentExecutionCleanup>, AgentExecutionPortError> {
        if self.closed.swap(true, Ordering::AcqRel) {
            return Ok(None);
        }
        self.port.close_scoped_ephemeral(&self.scope_key).await
    }
}

impl Drop for ScopedEphemeralGuard {
    fn drop(&mut self) {
        if !self.closed.swap(true, Ordering::AcqRel) {
            self.port.drop_scoped_ephemeral(&self.scope_key);
        }
    }
}

#[cfg(test)]
#[path = "execution_port_tests.rs"]
mod tests;
