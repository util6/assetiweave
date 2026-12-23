//! Agents 相关内核契约：AI 业务绑定解析与会话流端口（ADR-0029）。

pub mod ai_bindings;
pub mod session_stream_port;

pub use ai_bindings::{
    bindings_view, candidate_admission, candidate_disabled_reason, candidate_view,
    persisted_binding, resolve_binding, AiBindingCandidateView, AiBindingHiddenCandidates,
    AiBindingModelOption, AiBindingQuotaSummaryView, AiBindingSlotView, AiBusinessBindingsView,
    ResolvedAiBinding,
};
pub use session_stream_port::{
    noop_memory_agent_session_port, ActiveMemorySessionHandle, MemoryAgentSessionPort,
    MemoryAgentSessionSpec, NoopMemoryAgentSessionPort,
};
