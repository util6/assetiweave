#![cfg_attr(test, allow(clippy::disallowed_methods))]
pub mod acp;
pub mod application;
pub mod core;
pub mod domain;
pub mod drivers;
pub mod infrastructure;
pub mod sandbox;

// 常用顶级再导出
pub use domain::*;
pub use infrastructure::{
    AgentAvailability, AgentConnectionResult, AgentExecutionBackend, AgentExecutionRuntime,
    AgentExecutor, AgentModelOption, AgentModelsResult, AgentProbeError, AgentRegistry,
    AgentRegistryHandle, AiExecutionCancellation, AiExecutionCleanupReport, AiExecutionError,
    AiExecutionPhase, AiExecutionRequest, AiExecutionResult, ManagedAgentProcess,
    ManagedProcessError, PreparedSandbox, ProcessExit, ProcessTerminationReport, SandboxContext,
    SandboxError,
};
