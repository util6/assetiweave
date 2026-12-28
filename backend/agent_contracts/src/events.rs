use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    error::ProviderError,
    ids::{
        ItemId, MessageId, ProviderInstanceId, ProviderSessionId, ProviderThreadId, ProviderTurnId,
        RuntimeRequestId, SubagentId, ThreadId, TurnId,
    },
    provider::{
        ModelDescriptor, ProviderCapabilities, ProviderOptionDescriptor, UsageLimitsSnapshot,
    },
};

/// Completeness level of reported turn token usage.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnUsageStatus {
    Complete,
    Partial,
    #[default]
    Unavailable,
}

/// Canonical 5-counter turn token usage aligned with AssetIWeave's `conversation_turns.usage_json`.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct TurnUsage {
    pub input_tokens: u64,
    #[serde(default)]
    pub cached_input_tokens: u64,
    #[serde(default)]
    pub cache_creation_tokens: u64,
    #[serde(default)]
    pub reasoning_tokens: u64,
    pub output_tokens: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    #[serde(default)]
    pub usage_status: TurnUsageStatus,
    #[serde(default)]
    pub has_subagents: bool,
    #[serde(default)]
    pub models: Vec<String>,
}

impl TurnUsage {
    /// Returns true when all five token counters are zero (omitted when archiving empty turns).
    pub const fn is_all_zero(&self) -> bool {
        self.input_tokens == 0
            && self.cached_input_tokens == 0
            && self.cache_creation_tokens == 0
            && self.reasoning_tokens == 0
            && self.output_tokens == 0
    }
}

/// Lifecycle state of a live provider session.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderSessionState {
    Starting,
    Ready,
    Running,
    Waiting,
    Stopped,
    Error,
}

/// Category of tool execution reported by a provider.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolCallKind {
    CommandExecution,
    FileRead,
    FileChange,
    McpToolCall,
    WebSearch,
    ImageView,
    #[default]
    DynamicToolCall,
}

/// Lifecycle state of a single tool call item.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolCallStatus {
    Running,
    Completed,
    Failed,
    Declined,
    Cancelled,
}

/// File operation kind in a workspace change event.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FileChangeOperation {
    Create,
    Modify,
    Delete,
    Rename,
}

/// Single file change entry emitted by a provider turn.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct FileChangeEntry {
    pub operation: FileChangeOperation,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff: Option<String>,
}

/// Kind of planning artifact produced by a provider.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanUpdateKind {
    ProposedPlan,
    TodoList,
}

/// Status of an individual step inside a todo list plan update.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanStepStatus {
    Pending,
    Running,
    Completed,
}

/// Step item inside a plan artifact.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct PlanStep {
    pub id: String,
    pub text: String,
    pub status: PlanStepStatus,
}

/// Interactive runtime request category.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeRequestKind {
    Command,
    FileRead,
    FileChange,
    McpElicitation,
    Permission,
    UserInput,
}

/// Approval decision passed through unchanged to the provider.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalDecision {
    Accept,
    AcceptForSession,
    AcceptAlways,
    Decline,
    Cancel,
}

/// Native approval option exposed by a provider.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct ApprovalOption {
    pub option_id: String,
    pub decision: ApprovalDecision,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

/// Option inside a structured user-input question.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct UserInputQuestionOption {
    pub label: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

/// Structured user-input question presented during a turn.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct UserInputQuestion {
    pub id: String,
    pub header: String,
    pub question: String,
    #[serde(default)]
    pub options: Vec<UserInputQuestionOption>,
    #[serde(default)]
    pub multi_select: bool,
    #[serde(default)]
    pub allow_custom_answer: bool,
}

/// Execution state of a provider-native or app-owned subagent.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SubagentStatus {
    Running,
    Completed,
    Failed,
    Cancelled,
}

/// Terminal settlement outcome of a turn.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnTerminalStatus {
    Completed,
    Failed,
    Interrupted,
    Cancelled,
}

/// Unified event stream contract emitted by all [`crate::adapter::ProviderSession`] implementations.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ProviderEvent {
    /// Real protocol startup phase signal (`None` clears the indicator on first output or settlement).
    StartupPhase {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread_id: Option<ThreadId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        phase: Option<String>,
    },
    /// Provider session lifecycle transition.
    SessionStateChanged {
        session_id: ProviderSessionId,
        status: ProviderSessionState,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        capabilities: Option<ProviderCapabilities>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// Native provider thread binding established or refreshed.
    ThreadBound {
        thread_id: ThreadId,
        provider_thread_id: ProviderThreadId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        native_thread_id: Option<String>,
    },
    /// Provider confirmed turn execution started (gates safe early cancellation).
    TurnStarted {
        thread_id: ThreadId,
        turn_id: TurnId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        provider_turn_id: Option<ProviderTurnId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
    },
    /// Incremental assistant message text chunk.
    TextDelta {
        thread_id: ThreadId,
        turn_id: TurnId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item_id: Option<ItemId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message_id: Option<MessageId>,
        delta: String,
    },
    /// Completed assistant message text snapshot.
    TextCompleted {
        thread_id: ThreadId,
        turn_id: TurnId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item_id: Option<ItemId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message_id: Option<MessageId>,
        full_text: String,
    },
    /// Incremental reasoning/thinking chunk.
    ReasoningDelta {
        thread_id: ThreadId,
        turn_id: TurnId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item_id: Option<ItemId>,
        delta: String,
    },
    /// Tool call started.
    ToolCallStarted {
        thread_id: ThreadId,
        turn_id: TurnId,
        item_id: ItemId,
        tool_name: String,
        kind: ToolCallKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        input: Option<serde_json::Value>,
    },
    /// Streaming stdout/stderr output chunk for an active tool call.
    ToolCallOutputDelta {
        thread_id: ThreadId,
        turn_id: TurnId,
        item_id: ItemId,
        chunk: String,
    },
    /// Tool call reached terminal state.
    ToolCallCompleted {
        thread_id: ThreadId,
        turn_id: TurnId,
        item_id: ItemId,
        status: ToolCallStatus,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output: Option<serde_json::Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        exit_code: Option<i32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// File modifications emitted during a turn.
    FileChanged {
        thread_id: ThreadId,
        turn_id: TurnId,
        item_id: ItemId,
        changes: Vec<FileChangeEntry>,
    },
    /// Proposed plan or todo-list plan artifact update.
    PlanUpdated {
        thread_id: ThreadId,
        turn_id: TurnId,
        plan_id: String,
        kind: PlanUpdateKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        markdown: Option<String>,
        #[serde(default)]
        steps: Vec<PlanStep>,
        #[serde(default)]
        streaming: bool,
    },
    /// Native approval requested by provider (never auto-emulated).
    ApprovalRequested {
        thread_id: ThreadId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        turn_id: Option<TurnId>,
        request_id: RuntimeRequestId,
        kind: RuntimeRequestKind,
        prompt: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool_name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        command: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        raw_input: Option<serde_json::Value>,
        #[serde(default)]
        options: Vec<ApprovalOption>,
    },
    /// Approval request settled.
    ApprovalResolved {
        thread_id: ThreadId,
        request_id: RuntimeRequestId,
        decision: ApprovalDecision,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        feedback: Option<String>,
    },
    /// Interactive structured user-input questionnaire requested.
    UserInputRequested {
        thread_id: ThreadId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        turn_id: Option<TurnId>,
        request_id: RuntimeRequestId,
        questions: Vec<UserInputQuestion>,
    },
    /// Interactive user-input questionnaire settled.
    UserInputResolved {
        thread_id: ThreadId,
        request_id: RuntimeRequestId,
        answers: BTreeMap<String, serde_json::Value>,
    },
    /// Subagent batch or child task status update (isolated from parent turn completion).
    SubagentUpdated {
        thread_id: ThreadId,
        subagent_id: SubagentId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent_turn_id: Option<TurnId>,
        role: String,
        status: SubagentStatus,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prompt_summary: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        progress: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        result_summary: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        child_thread_id: Option<ThreadId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        native_session_id: Option<String>,
    },
    /// Pending background work count update (prevents idle cleanup from killing live child processes).
    BackgroundWorkUpdated {
        thread_id: ThreadId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        provider_turn_id: Option<ProviderTurnId>,
        pending_count: usize,
    },
    /// Per-turn token usage telemetry.
    TurnUsageReported {
        thread_id: ThreadId,
        turn_id: TurnId,
        usage: TurnUsage,
    },
    /// Terminal turn settlement; settles open tools, subagents, and pending requests.
    TurnTerminal {
        thread_id: ThreadId,
        turn_id: TurnId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        provider_turn_id: Option<ProviderTurnId>,
        status: TurnTerminalStatus,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<ProviderError>,
        #[serde(default)]
        prompt_dropped: bool,
        #[serde(default)]
        thread_reusable: bool,
    },
    /// Updated model catalog discovered for an instance.
    ModelsDiscovered {
        instance_id: ProviderInstanceId,
        models: Vec<ModelDescriptor>,
    },
    /// Updated usage limit snapshot for an instance.
    UsageLimitsUpdated {
        instance_id: ProviderInstanceId,
        limits: UsageLimitsSnapshot,
    },
    /// Dynamic session config options advertised after session open or model run.
    ConfigOptionsUpdated {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread_id: Option<ThreadId>,
        options: Vec<ProviderOptionDescriptor>,
    },
}

#[cfg(test)]
#[path = "events_tests.rs"]
mod tests;
