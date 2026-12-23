//! Agents 编排与视图（ADR-0029：`asset_service::agents` 命名空间）。

pub mod agent;
pub mod session_item_view;
pub mod session_view;

#[cfg(test)]
#[path = "agent_tests.rs"]
mod agent_tests;

pub use agent::{AgentConnectionCheckRequest, AgentModelsRequest};
pub use asset_core::contracts::agents::*;
pub use session_view::{
    AgentSessionGetParams, AgentSessionGetResult, AgentSessionUnavailableView, AgentSessionView,
};

pub use agent_contracts::session::{
    AgentInfoView, AgentSessionContextView, AgentSessionRef, AgentSessionTerminalView,
};
pub use agent_engine::domain::agents::AgentConnectionCheckMode;
pub use agent_engine::domain::AgentCatalogEntry;
pub use agent_engine::infrastructure::{AgentConnectionResult, AgentModelsResult};
