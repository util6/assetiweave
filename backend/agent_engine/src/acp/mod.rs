//! Strict generic ACP runtime.

pub mod bridge;
pub mod capabilities;
pub mod client;
pub mod events;
pub mod flavor;
pub mod mcp_bridge;
pub mod protocol_log;
#[cfg(test)]
pub mod replay;
pub mod runtime;
pub mod terminals;
pub mod transport;

pub use capabilities::{auth_method, capabilities_from_handshake, probed_version};
pub use client::{AcpClientOptions, ToolPolicy};
pub use flavor::SharedAcpFlavorHook;
pub use protocol_log::{NullProtocolLogger, ProtocolLogSink};
#[cfg(test)]
pub use replay::{replay_transport, ReplayHandle, ReplayScript};
pub use runtime::{AcpRuntimeOptions, AcpSessionRuntime};
pub use transport::{spawn_process_transport, AcpProcessHandle, AcpSpawnSpec};
