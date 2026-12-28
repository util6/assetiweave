use std::{collections::BTreeMap, pin::Pin};

use async_trait::async_trait;
use futures_core::Stream;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    error::ProviderError,
    events::{ApprovalDecision, ProviderEvent},
    execution_port::AgentExecutionMode,
    extensions::{PackedPrompt, StorageLayout},
    ids::{
        DriverKind, MessageId, ProviderInstanceId, ProviderSessionId, ProviderThreadId,
        ProviderTurnId, RuntimeRequestId, ThreadId, TurnId,
    },
    inference::{InferenceEvent, InferenceEventStream, InferenceRequest, InferenceResponse},
    provider::{
        CapabilityProbe, InteractionMode, ModelDescriptor, ModelSelection, PermissionMode,
        ProbeMode, ProviderCapabilities, ProviderInstanceConfig, ProviderStatusSnapshot,
        UsageLimitsSnapshot,
    },
    quota::UsageRefreshTrigger,
};

/// Async stream of [`ProviderEvent`] frames emitted by a live [`ProviderSession`].
pub type ProviderEventStream =
    Pin<Box<dyn Stream<Item = Result<ProviderEvent, ProviderError>> + Send>>;

/// Proof that [`ProviderAdapter::read_usage_limits_for`] has already checked
/// [`UsageRefreshTrigger::allows`] for this driver.
///
/// Constructible only inside `agent_contracts`, so callers outside the contract crate cannot
/// invoke [`ProviderAdapter::read_usage_limits`] directly and bypass the `ManualOnly` guard.
#[derive(Clone, Copy, Debug)]
pub struct UsageReadPermit(());

/// Attachment kind associated with a user turn message.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatAttachmentKind {
    Image,
    File,
}

/// Out-of-workspace attachment reference passed into a turn.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct ChatAttachment {
    pub id: String,
    pub kind: ChatAttachmentKind,
    pub name: String,
    pub mime_type: String,
    pub stored_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
}

/// User message payload bound to a turn start or active steer request.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct TurnMessageInput {
    pub message_id: MessageId,
    pub packed_prompt: PackedPrompt,
    #[serde(default)]
    pub attachments: Vec<ChatAttachment>,
}

/// Native provider thread binding owned by a specific [`ProviderInstanceId`].
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct ProviderThreadBinding {
    pub provider_thread_id: ProviderThreadId,
    pub driver: DriverKind,
    pub instance_id: ProviderInstanceId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_thread_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_storage_root: Option<String>,
}

/// Historical transcript snapshot read back from a provider thread.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct ProviderThreadSnapshot {
    pub binding: ProviderThreadBinding,
    #[serde(default)]
    pub messages: Vec<serde_json::Value>,
    #[serde(default)]
    pub pending_requests: Vec<serde_json::Value>,
}

/// Input parameters for [`ProviderAdapter::open_session`].
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct OpenSessionRequest {
    pub thread_id: ThreadId,
    pub provider_session_id: ProviderSessionId,
    pub instance_config: ProviderInstanceConfig,
    #[serde(default)]
    pub storage_layout: StorageLayout,
    pub cwd: String,
    #[serde(default)]
    pub extra_roots: Vec<String>,
    #[serde(default)]
    pub permission_mode: PermissionMode,
    #[serde(default)]
    pub interaction_mode: InteractionMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_selection: Option<ModelSelection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume_native_thread_id: Option<String>,
    /// Session persistence intent.
    ///
    /// `None` keeps today's behaviour: an ordinary interactive session whose native state is
    /// kept so it can be resumed later. `Some(AgentExecutionMode::OneShot)` asks the driver
    /// for a traceless single turn, which each driver must honour in its own way:
    /// Codex turns on `thread/start { ephemeral: true }`, Claude adds
    /// `--no-session-persistence` **at spawn time**, and ACP agents get an internal-task
    /// client identity plus a mandatory `session/delete` teardown.
    ///
    /// This lives on the request rather than in a separate trait method precisely because
    /// those decisions are made while spawning, before any session exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution_mode: Option<AgentExecutionMode>,
}

impl OpenSessionRequest {
    /// Returns true when the caller asked for a traceless session (`OneShot` or `ScopedEphemeral`).
    pub fn is_ephemeral(&self) -> bool {
        matches!(
            self.execution_mode,
            Some(AgentExecutionMode::OneShot | AgentExecutionMode::ScopedEphemeral { .. })
        )
    }
}

/// Input parameters for [`ProviderSession::ensure_thread`].
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct EnsureThreadRequest {
    pub thread_id: ThreadId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub model_selection: ModelSelection,
    pub permission_mode: PermissionMode,
    pub interaction_mode: InteractionMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub existing_binding: Option<ProviderThreadBinding>,
    #[serde(default)]
    pub force_new_native_thread: bool,
}

/// Input parameters for [`ProviderSession::start_turn`].
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct StartTurnRequest {
    pub thread_id: ThreadId,
    pub turn_id: TurnId,
    pub binding: ProviderThreadBinding,
    pub message: TurnMessageInput,
    pub model_selection: ModelSelection,
    pub permission_mode: PermissionMode,
    pub interaction_mode: InteractionMode,
    #[serde(default)]
    pub resume: bool,
    #[serde(default)]
    pub continuation: bool,
}

/// Input parameters for steering an active in-flight turn.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct SteerTurnRequest {
    pub thread_id: ThreadId,
    pub binding: ProviderThreadBinding,
    pub provider_turn_id: ProviderTurnId,
    pub message: TurnMessageInput,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_selection: Option<ModelSelection>,
}

/// Input parameters for interrupting an active turn.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct InterruptTurnRequest {
    pub binding: ProviderThreadBinding,
    pub provider_turn_id: ProviderTurnId,
    #[serde(default)]
    pub request_runtime_restart: bool,
}

/// User response delivered back to a pending provider runtime request.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct RuntimeRequestResponse {
    pub request_id: RuntimeRequestId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision: Option<ApprovalDecision>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub option_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feedback: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answers: Option<BTreeMap<String, serde_json::Value>>,
}

/// Target point for a synchronized conversation rollback.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RollbackTarget {
    ThreadStart,
    ProviderTurn {
        provider_turn_id: ProviderTurnId,
        turn_ordinal: u32,
    },
}

/// Input parameters for [`ProviderSession::rollback_thread`].
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct RollbackThreadRequest {
    pub binding: ProviderThreadBinding,
    pub target: RollbackTarget,
}

/// Input parameters for [`ProviderSession::fork_thread`].
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct ForkThreadRequest {
    pub source_binding: ProviderThreadBinding,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_turn_id: Option<ProviderTurnId>,
    pub target_thread_id: ThreadId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_selection: Option<ModelSelection>,
}

/// Input for planning how switching between two instances/models should transition a thread.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct SelectionTransitionRequest {
    pub from_instance: ProviderInstanceConfig,
    pub to_instance: ProviderInstanceConfig,
    pub from_selection: ModelSelection,
    pub to_selection: ModelSelection,
}

/// Strategy selected when switching provider instances or models on an active thread.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SelectionTransitionStrategy {
    /// Same running session can switch model/effort or compatible Shadow Home in place.
    InPlace,
    /// Shared native storage allows seamless session reload without handoff summary.
    NativeReload,
    /// Requires deterministic Portable Handoff into a clean session on the target instance.
    PortableHandoff,
}

/// Transition plan returned by [`ProviderAdapter::plan_selection_transition`].
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct SelectionTransitionPlan {
    pub strategy: SelectionTransitionStrategy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Live provider session runtime bound to a single [`ProviderInstanceConfig`].
#[async_trait]
pub trait ProviderSession: Send + Sync {
    /// Returns the owning account instance ID.
    fn instance_id(&self) -> &ProviderInstanceId;

    /// Returns the underlying driver kind.
    fn driver_kind(&self) -> DriverKind;

    /// Returns the session handle ID.
    fn provider_session_id(&self) -> &ProviderSessionId;

    /// Returns the session's declared runtime capabilities.
    fn capabilities(&self) -> &ProviderCapabilities;

    /// Subscribes to the live stream of normalized [`ProviderEvent`] frames.
    fn subscribe_events(&self) -> ProviderEventStream;

    /// Ensures a native provider thread exists and binds it to the application thread.
    async fn ensure_thread(
        &self,
        input: EnsureThreadRequest,
    ) -> Result<ProviderThreadBinding, ProviderError>;

    /// Starts executing a user turn on the bound native thread.
    async fn start_turn(&self, input: StartTurnRequest) -> Result<(), ProviderError>;

    /// Steers an active turn in-flight when supported by capabilities.
    async fn steer_turn(&self, input: SteerTurnRequest) -> Result<(), ProviderError>;

    /// Interrupts an active turn.
    async fn interrupt_turn(&self, input: InterruptTurnRequest) -> Result<(), ProviderError>;

    /// Delivers an approval or questionnaire response to a pending runtime request.
    async fn respond_runtime_request(
        &self,
        input: RuntimeRequestResponse,
    ) -> Result<(), ProviderError>;

    /// Rolls back native conversation state to `target`, or fails before filesystem changes if unsupported.
    async fn rollback_thread(
        &self,
        input: RollbackThreadRequest,
    ) -> Result<ProviderThreadSnapshot, ProviderError>;

    /// Forks a native thread when supported, or returns [`ProviderError::UnsupportedCapability`].
    async fn fork_thread(
        &self,
        input: ForkThreadRequest,
    ) -> Result<ProviderThreadBinding, ProviderError>;

    /// Reads the current snapshot of a native provider thread.
    async fn read_thread_snapshot(
        &self,
        provider_thread_id: &ProviderThreadId,
    ) -> Result<ProviderThreadSnapshot, ProviderError>;

    /// Reports whether background work or subagents remain active for `provider_thread_id`.
    async fn has_pending_background_work(
        &self,
        provider_thread_id: &ProviderThreadId,
    ) -> Result<bool, ProviderError> {
        let _ = provider_thread_id;
        Ok(false)
    }

    /// Deletes the native session so a traceless execution leaves nothing in the agent's history.
    ///
    /// Returns `Ok(false)` when the protocol declares no deletion at all, so callers can invoke
    /// this unconditionally; a driver that declares deletion but fails returns `Err`.
    async fn delete_session(&self) -> Result<bool, ProviderError> {
        Ok(false)
    }

    /// Waits until any owned child process has actually exited.
    ///
    /// Teardown must await this **before** reclaiming a scratch directory: a child that is
    /// still writing can recreate files after the directory is removed. A session that owns no
    /// child process returns `true` immediately.
    async fn wait_for_process_exit(&self, _timeout: std::time::Duration) -> bool {
        true
    }

    /// Gracefully closes the session and reaps any owned child process.
    async fn close(&self) -> Result<(), ProviderError>;
}

/// Top-level async driver contract implemented by all protocol/vendor drivers in `agent_engine`.
#[async_trait]
pub trait ProviderAdapter: Send + Sync {
    /// Returns the driver family identifier handled by this adapter.
    fn driver_kind(&self) -> DriverKind;

    /// Returns honest declarative capabilities for the given instance configuration.
    async fn capabilities(
        &self,
        config: &ProviderInstanceConfig,
    ) -> Result<ProviderCapabilities, ProviderError>;

    /// Runs a lightweight capability handshake that must not create any session.
    ///
    /// This is the「零会话污染」seam used right after a marketplace install or a custom ACP
    /// registration to light up the capability matrix. The default implementation falls back
    /// to the driver's declarative capabilities for the currently detected binary version.
    async fn probe_capabilities(
        &self,
        config: &ProviderInstanceConfig,
    ) -> Result<CapabilityProbe, ProviderError> {
        Ok(CapabilityProbe {
            capabilities: self.capabilities(config).await?,
            probed_version: None,
            auth_method: None,
        })
    }

    /// Probes status and cached/live availability according to `mode` ([`ProbeMode::Passive`] must not start full sessions).
    async fn probe_status(
        &self,
        config: &ProviderInstanceConfig,
        mode: ProbeMode,
    ) -> Result<ProviderStatusSnapshot, ProviderError>;

    /// Discovers models accessible to the given account instance.
    async fn discover_models(
        &self,
        config: &ProviderInstanceConfig,
    ) -> Result<Vec<ModelDescriptor>, ProviderError>;

    /// Reads account usage limit windows when supported by this driver.
    ///
    /// Host callers must use [`Self::read_usage_limits_for`], which supplies [`UsageReadPermit`]
    /// only after validating [`UsageRefreshTrigger::allows`].
    async fn read_usage_limits(
        &self,
        config: &ProviderInstanceConfig,
        _permit: UsageReadPermit,
    ) -> Result<Option<UsageLimitsSnapshot>, ProviderError> {
        let _ = config;
        Ok(None)
    }

    /// Reads usage limits on behalf of `trigger`, refusing automatic reads for
    /// [`RefreshPolicy::ManualOnly`](crate::quota::RefreshPolicy::ManualOnly) drivers.
    ///
    /// Every host path that wants quota **must** go through this method rather than
    /// [`Self::read_usage_limits`]: the guard is enforced here, at the seam, so an
    /// automatic flow that forgets to check the policy still performs zero upstream
    /// calls for a locked driver.
    async fn read_usage_limits_for(
        &self,
        config: &ProviderInstanceConfig,
        trigger: UsageRefreshTrigger,
    ) -> Result<Option<UsageLimitsSnapshot>, ProviderError> {
        if !trigger.allows(&self.driver_kind()) {
            return Ok(None);
        }
        self.read_usage_limits(config, UsageReadPermit(())).await
    }

    /// Determines whether switching instances/models can proceed in-place or requires Portable Handoff.
    async fn plan_selection_transition(
        &self,
        input: SelectionTransitionRequest,
    ) -> Result<SelectionTransitionPlan, ProviderError> {
        let strategy = if input.from_instance.instance_id == input.to_instance.instance_id {
            SelectionTransitionStrategy::InPlace
        } else {
            SelectionTransitionStrategy::PortableHandoff
        };
        Ok(SelectionTransitionPlan {
            strategy,
            reason: None,
        })
    }

    /// Executes a stateless structured inference request (zero `cwd` or session lifecycle).
    ///
    /// Direct HTTP API drivers implement this natively; session-only drivers keep this default
    /// refusal unless they expose native stateless inference.
    async fn run_inference(
        &self,
        _input: InferenceRequest,
    ) -> Result<InferenceResponse, ProviderError> {
        Err(ProviderError::UnsupportedCapability {
            capability: "stateless_inference".to_string(),
            message: format!(
                "driver '{}' does not support native stateless inference",
                self.driver_kind()
            ),
        })
    }

    /// Executes a stateless structured inference request as an event stream.
    ///
    /// Drivers that speak SSE streaming should override this to emit incremental deltas; the
    /// default delegates to [`Self::run_inference`] and yields a single `Completed` event.
    async fn run_inference_stream(
        &self,
        input: InferenceRequest,
    ) -> Result<InferenceEventStream, ProviderError> {
        let response = self.run_inference(input).await?;
        let item = Ok(InferenceEvent::Completed(response));
        Ok(Box::pin(SingleItemStream(Some(item))))
    }

    /// Opens an isolated session scoped to `input.instance_config`.
    ///
    /// Pure inference drivers (e.g. Direct HTTP API) keep this default refusal instead of
    /// pretending to host a stateful `ProviderSession`.
    async fn open_session(
        &self,
        _input: OpenSessionRequest,
    ) -> Result<Box<dyn ProviderSession>, ProviderError> {
        Err(ProviderError::UnsupportedCapability {
            capability: "agent_session".to_string(),
            message: format!(
                "driver '{}' does not support stateful agent sessions",
                self.driver_kind()
            ),
        })
    }
}

struct SingleItemStream<T>(Option<T>);

impl<T: Unpin> Stream for SingleItemStream<T> {
    type Item = T;

    fn poll_next(
        mut self: Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        std::task::Poll::Ready(self.0.take())
    }
}

#[cfg(test)]
#[path = "adapter_tests.rs"]
mod tests;
