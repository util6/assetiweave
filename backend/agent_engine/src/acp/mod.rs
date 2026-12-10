//! Strict generic ACP runtime.

pub mod bridge;
pub mod capabilities;
pub mod client;
pub mod events;
pub mod flavor;
pub mod mcp_bridge;
pub mod protocol_log;
pub mod replay;
pub mod runtime;
pub mod terminals;
pub mod transport;

pub use bridge::{
    answers_to_content, elicitation_questions, AcpBridge, InputChoice, PermissionChoice,
};
pub use capabilities::{auth_method, capabilities_from_handshake, handshake_probe, probed_version};
pub use client::{AcpClientOptions, AcpConnection, ToolPolicy};
pub use flavor::SharedAcpFlavorHook;
pub use mcp_bridge::McpBridge;
pub use protocol_log::{Direction, NdjsonProtocolLogger, NullProtocolLogger, ProtocolLogSink};
pub use replay::{replay_transport, ReplayHandle, ReplayPhase, ReplayScript};
pub use runtime::{
    process_error, response_status, stop_reason_status, AcpRuntimeOptions, AcpSessionRuntime,
};
pub use terminals::ClientTerminalRegistry;
pub use transport::{
    spawn_process_transport, AcpLines, AcpProcessHandle, AcpSpawnSpec, ProcessExitInfo,
};
