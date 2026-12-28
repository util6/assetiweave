#![cfg_attr(test, allow(clippy::disallowed_methods))]
//! Zero-I/O, zero-database pure domain contracts for the AssetIWeave control plane.
//!
//! This crate is the bottom-most leaf of the control-plane topology:
//! `agent_contracts` <- `agent_engine` <- `agent_providers`, with `asset_core` depending on
//! `agent_contracts` alone through the narrow ports declared here. `agent_providers` never
//! depends on `agent_engine` or `asset_core` in production, which is why every port that
//! crosses back towards the main database is declared in this crate and injected at the
//! host composition root.

pub mod acp_flavor;
pub mod adapter;
pub mod connectivity;
pub mod envelope;
pub mod error;
pub mod events;
pub mod execution_port;
pub mod extensions;
pub mod ids;
pub mod inference;
pub mod managed_stream_port;
pub mod permission_lock;
pub mod provider;
pub mod quota;
pub mod session;
pub mod workload;

pub mod ai_binding;

pub use acp_flavor::{
    AcpExtensionNotification, AcpFlavorContext, AcpFlavorHook, AcpMcpTransport, EmptyAcpFlavorHook,
};
pub use adapter::{
    ChatAttachment, ChatAttachmentKind, EnsureThreadRequest, ForkThreadRequest,
    InterruptTurnRequest, OpenSessionRequest, ProviderAdapter, ProviderEventStream,
    ProviderSession, ProviderThreadBinding, ProviderThreadSnapshot, RollbackTarget,
    RollbackThreadRequest, RuntimeRequestResponse, SelectionTransitionPlan,
    SelectionTransitionRequest, SelectionTransitionStrategy, StartTurnRequest, SteerTurnRequest,
    TurnMessageInput, UsageReadPermit,
};
pub use ai_binding::{AiBindingRepairReason, AiBusinessBinding, AiBusinessSlot};
pub use connectivity::{
    ConnectivityStatus, ModelVerificationRecord, ProbeSessionReceipt, ProbeSessionSink,
};
pub use envelope::{
    CommandEnvelope, ControlPlaneCommand, ControlPlaneEvent, OrderedEventEnvelope, StreamFrame,
    SubscribeShellRequest, SubscribeThreadRequest,
};
pub use error::{ContractValidationError, ProviderError};
pub use events::{
    ApprovalDecision, ApprovalOption, FileChangeEntry, FileChangeOperation, PlanStep,
    PlanStepStatus, PlanUpdateKind, ProviderEvent, ProviderSessionState, RuntimeRequestKind,
    SubagentStatus, ToolCallKind, ToolCallStatus, TurnTerminalStatus, TurnUsage, TurnUsageStatus,
    UserInputQuestion, UserInputQuestionOption,
};
pub use execution_port::{
    AgentAvailabilitySnapshot, AgentBindingCandidate, AgentBindingQuotaSummary,
    AgentExecutionApprovalHook, AgentExecutionCleanup, AgentExecutionErrorView,
    AgentExecutionLimits, AgentExecutionMode, AgentExecutionObserver, AgentExecutionPhase,
    AgentExecutionPort, AgentExecutionPortError, AgentExecutionPurpose, AgentExecutionRequest,
    AgentExecutionResponse, AgentExecutionTarget, AgentRecallToolScope, AgentTargetSummary,
    ExecutionCancellation, ExecutionRouteTarget, ScopedEphemeralGuard, MAX_EXECUTION_PROMPT_BYTES,
};
pub use extensions::{
    EventProjector, PackedPrompt, ProjectionContext, ProjectionError, PromptContextNote,
    PromptPackInput, PromptPacker, StandardPromptPacker, StorageLayout,
};
pub use ids::{
    CheckpointId, CommandId, ContextHandoffId, DriverKind, EnvironmentId, EventId, FailoverPoolId,
    ItemId, MessageId, PortablePath, ProviderInstanceId, ProviderSessionId, ProviderThreadId,
    ProviderTurnId, RunId, RuntimeRequestId, SubagentId, TeamSlotId, TeamWorkspaceId, ThreadId,
    TurnId,
};
pub use inference::{
    InferenceContentPart, InferenceEvent, InferenceEventStream, InferenceInput, InferenceMessage,
    InferenceRequest, InferenceResponse, InferenceResponseFormat, InferenceRole,
    InferenceStopReason, InferenceToolCall, InferenceToolDefinition, InferenceWireApi,
    StructuredOutputMode,
};
pub use managed_stream_port::{
    ManagedConversationStream, ManagedConversationStreamPort, ManagedConversationStreamPortError,
};
pub use permission_lock::{plan_permission_relock, PermissionLockOption, PermissionRelock};
pub use provider::{
    is_default_model_sentinel, is_valid_env_var_name, CapabilityProbe, CapabilityProbeState,
    InstanceModelPreferences, ModelDescriptor, ModelPreference, ModelSelection, PermissionMode,
    ProbeMode, ProviderAuthStatus, ProviderCapabilities, ProviderEnvVar, ProviderHealthState,
    ProviderInstanceConfig, ProviderOptionChoice, ProviderOptionDescriptor,
    ProviderOptionSelection, ProviderStatusSnapshot, UsageLimitWindow, UsageLimitsSnapshot,
    UsageUnavailableReason, UsageWindowKind, CLAUDE_AUTO_COMPACT_MAX_TOKENS,
    CLAUDE_AUTO_COMPACT_MIN_TOKENS, DEFAULT_MODEL_SENTINEL, DISTRIBUTION_PREFERENCE_VALUES,
};
pub use quota::{
    classify_quota_mode, refresh_policy_for, QuotaMode, RefreshPolicy, UsageBalance,
    UsageRefreshTrigger,
};
pub use session::{
    AgentInfoView, AgentSessionContextView, AgentSessionRef, AgentSessionTerminalView,
};
pub use workload::{
    admission_for_purpose, evaluate_requirements, missing_capabilities, AiWorkloadClass,
    Capability, CapabilityAdmission,
};
