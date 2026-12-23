//! Agents 编排与视图（ADR-0029：`asset_service::agents` 命名空间）。

mod agent;
pub(crate) mod memory_session;
mod session_item_view;
mod session_view;

#[cfg(test)]
#[path = "agent_tests.rs"]
mod agent_tests;

pub use agent::{AgentConnectionCheckRequest, AgentModelsRequest};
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

pub use agent_contracts::session::{
    AgentInfoView, AgentSessionContextView, AgentSessionRef, AgentSessionTerminalView,
};
pub use agent_engine::domain::agents::AgentConnectionCheckMode;
pub use agent_engine::domain::AgentCatalogEntry;
pub use agent_engine::infrastructure::{AgentConnectionResult, AgentModelsResult};
