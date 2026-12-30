//! Agents 编排与视图（ADR-0029：`asset_service::agents` 命名空间）。

mod agent;
mod event_bridge;
pub(crate) mod memory_session;
pub(crate) mod runtime;
pub(crate) mod session_events;
mod session_item_view;
pub(crate) mod session_streams;
mod session_view;

#[cfg(test)]
#[path = "agent_tests.rs"]
mod agent_tests;

pub use agent::{
    AgentCatalogEntry, AgentConnectionCheckMode, AgentConnectionCheckRequest,
    AgentConnectionResult, AgentDefinitionError, AgentId, AgentModelOption, AgentModelsRequest,
    AgentModelsResult, DeclaredAgentCapabilities,
};
pub use agent_contracts::session::{
    AgentInfoView, AgentSessionContextView, AgentSessionRef, AgentSessionTerminalView,
};
pub use asset_core::contracts::agents::{
    bindings_view, candidate_admission, candidate_disabled_reason, candidate_view,
    persisted_binding, resolve_binding, AiBindingCandidateView, AiBindingHiddenCandidates,
    AiBindingModelOption, AiBindingQuotaSummaryView, AiBindingSlotView, AiBusinessBindingsView,
    ResolvedAiBinding,
};
pub use session_view::{
    AgentSessionGetParams, AgentSessionGetResult, AgentSessionUnavailableView,
    AgentSessionUpdatedEvent, AgentSessionView,
};
