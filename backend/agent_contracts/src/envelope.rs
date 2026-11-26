use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    adapter::ChatAttachment,
    events::{ApprovalDecision, ProviderEvent, TurnTerminalStatus, TurnUsage},
    ids::{
        CheckpointId, CommandId, ContextHandoffId, EnvironmentId, EventId, FailoverPoolId,
        MessageId, PortablePath, ProviderInstanceId, RuntimeRequestId, TeamSlotId, TeamWorkspaceId,
        ThreadId, TurnId,
    },
    provider::{InteractionMode, ModelSelection, PermissionMode},
};

/// Idempotent command envelope shared across desktop Tauri IPC and remote WebSocket RPC.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct CommandEnvelope<P = ControlPlaneCommand> {
    /// Client-generated idempotency key deduplicated by `orchestration_command_receipts`.
    pub command_id: CommandId,
    /// Optional target environment ID for route verification across remote links.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment_id: Option<EnvironmentId>,
    /// Timestamp when the command was constructed by the caller.
    #[schemars(with = "String")]
    pub issued_at: DateTime<Utc>,
    /// Strongly-typed orchestration command payload.
    pub payload: P,
}

/// Ordered domain event envelope carrying a globally monotonic sequence number for gapless catch-up.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct OrderedEventEnvelope<P = ControlPlaneEvent> {
    /// Globally monotonic event sequence stored in `orchestration_events`.
    pub sequence: u64,
    /// Unique event identifier.
    pub event_id: EventId,
    /// Owning thread when the event is thread-scoped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<ThreadId>,
    /// Causing command ID for optimistic receipt convergence on clients.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_id: Option<CommandId>,
    /// Timestamp when the event was committed.
    #[schemars(with = "String")]
    pub occurred_at: DateTime<Utc>,
    /// Event payload.
    pub payload: P,
}

/// Canonical orchestration command variants transported inside [`CommandEnvelope`].
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ControlPlaneCommand {
    /// Creates a new orchestration thread bound to a workspace path and instance selection.
    CreateThread {
        thread_id: ThreadId,
        title: String,
        project_path: PortablePath,
        model_selection: ModelSelection,
        #[serde(default)]
        permission_mode: PermissionMode,
        #[serde(default)]
        interaction_mode: InteractionMode,
        #[serde(default)]
        use_worktree: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        failover_pool_id: Option<FailoverPoolId>,
    },
    /// Dispatches a user message (start immediately, steer active, or queue).
    SendMessage {
        thread_id: ThreadId,
        message_id: MessageId,
        text: String,
        #[serde(default)]
        attachments: Vec<ChatAttachment>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model_selection: Option<ModelSelection>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        interaction_mode: Option<InteractionMode>,
        #[serde(default)]
        fresh_context: bool,
    },
    /// Interrupts the active run on a thread.
    InterruptTurn {
        thread_id: ThreadId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        turn_id: Option<TurnId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    /// Responds to a pending approval or user-input runtime request.
    RespondRuntimeRequest {
        thread_id: ThreadId,
        request_id: RuntimeRequestId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        decision: Option<ApprovalDecision>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        option_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        feedback: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        answers: Option<serde_json::Value>,
    },
    /// Switches the thread's provider instance or model selection.
    SwitchProvider {
        thread_id: ThreadId,
        model_selection: ModelSelection,
    },
    /// Updates thread permission mode.
    SetPermissionMode {
        thread_id: ThreadId,
        permission_mode: PermissionMode,
    },
    /// Updates thread interaction mode (`default` / `plan`).
    SetInteractionMode {
        thread_id: ThreadId,
        interaction_mode: InteractionMode,
    },
    /// Rolls back a thread to a recorded checkpoint (and native conversation when supported).
    RollbackThread {
        thread_id: ThreadId,
        checkpoint_id: CheckpointId,
        #[serde(default = "default_true")]
        restore_files: bool,
    },
    /// Forks a thread from a historical turn or checkpoint.
    ForkThread {
        source_thread_id: ThreadId,
        target_thread_id: ThreadId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        turn_id: Option<TurnId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
    },
    /// Archives a thread without deleting projections.
    ArchiveThread { thread_id: ThreadId },
    /// Soft-deletes a thread.
    DeleteThread { thread_id: ThreadId },
    /// Forward-compatible custom or domain-extension command.
    Custom {
        kind: String,
        payload: serde_json::Value,
    },
}

const fn default_true() -> bool {
    true
}

/// Canonical committed orchestration event variants wrapped inside [`OrderedEventEnvelope`].
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ControlPlaneEvent {
    /// Thread record committed.
    ThreadCreated {
        thread_id: ThreadId,
        title: String,
        project_path: PortablePath,
        model_selection: ModelSelection,
        permission_mode: PermissionMode,
        interaction_mode: InteractionMode,
    },
    /// Thread metadata, archive/delete state, or mode updated.
    ThreadUpdated {
        thread_id: ThreadId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        permission_mode: Option<PermissionMode>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        interaction_mode: Option<InteractionMode>,
        #[serde(default)]
        archived: bool,
        #[serde(default)]
        deleted: bool,
    },
    /// Normalized provider stream event committed into the orchestration timeline.
    ProviderEventObserved { event: ProviderEvent },
    /// Authoritative turn settlement committed with clean user input and token usage.
    TurnSettled {
        thread_id: ThreadId,
        turn_id: TurnId,
        raw_user_input: String,
        status: TurnTerminalStatus,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        usage: Option<TurnUsage>,
    },
    /// Provider instance switched on a thread (in-place or via Portable Handoff).
    ProviderSwitched {
        thread_id: ThreadId,
        from_instance_id: ProviderInstanceId,
        to_instance_id: ProviderInstanceId,
        model: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        handoff_id: Option<ContextHandoffId>,
    },
    /// Auto-failover pool transitioned a rate-limited thread to a backup instance.
    FailoverTriggered {
        thread_id: ThreadId,
        pool_id: FailoverPoolId,
        from_instance_id: ProviderInstanceId,
        to_instance_id: ProviderInstanceId,
        #[schemars(with = "Option<String>")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cooldown_until: Option<DateTime<Utc>>,
    },
    /// Auto-failover pool exhausted all healthy candidates.
    FailoverExhausted {
        thread_id: ThreadId,
        pool_id: FailoverPoolId,
        #[schemars(with = "Option<String>")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        earliest_recovery_at: Option<DateTime<Utc>>,
    },
    /// Multi-account team slot created or updated.
    TeamSlotUpdated {
        team_id: TeamWorkspaceId,
        slot_id: TeamSlotId,
        thread_id: ThreadId,
        role_name: String,
    },
    /// Git checkpoint captured for a thread turn.
    CheckpointCaptured {
        thread_id: ThreadId,
        turn_id: TurnId,
        checkpoint_id: CheckpointId,
        git_ref: String,
        provider_rollbackable: bool,
    },
    /// Portable context handoff record created or updated.
    ContextHandoffUpdated {
        thread_id: ThreadId,
        handoff_id: ContextHandoffId,
        to_instance_id: ProviderInstanceId,
        strategy: String,
    },
    /// Forward-compatible custom or future-extension event.
    Custom {
        kind: String,
        payload: serde_json::Value,
    },
}

/// Subscription request for the global shell event stream.
#[derive(Clone, Debug, Default, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct SubscribeShellRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since_sequence: Option<u64>,
    #[serde(default)]
    pub request_completion_marker: bool,
}

/// Subscription request for a single thread's ordered event stream.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct SubscribeThreadRequest {
    pub thread_id: ThreadId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since_sequence: Option<u64>,
    #[serde(default)]
    pub request_completion_marker: bool,
}

/// Unified stream frame emitted by both local Tauri event channels and remote WebSocket transport.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(tag = "frame", rename_all = "snake_case")]
pub enum StreamFrame<P = ControlPlaneEvent> {
    /// Initial projection snapshot when subscribing without `since_sequence` or after replay gap.
    Snapshot {
        snapshot_sequence: u64,
        payload: serde_json::Value,
    },
    /// Incremental ordered domain event envelope.
    Event(OrderedEventEnvelope<P>),
    /// Replay catch-up boundary marker signaling client is caught up to live tail.
    Synchronized { sequence: u64 },
    /// Requested `since_sequence` fell behind bounded log retention; client must re-fetch snapshot.
    SnapshotRequired { earliest_sequence: u64 },
}

#[cfg(test)]
#[path = "envelope_tests.rs"]
mod tests;
