pub mod config;
pub mod kernel_runtime;
pub mod session_streams;
pub mod shutdown;
pub mod slice_runtimes;
pub mod storage_migration;

#[allow(unused_imports)]
pub use crate::backend::infrastructure::{InfraError, InfraResult};
pub use config::RuntimeConfig;
pub use kernel_runtime::KernelRuntime;
pub use session_streams::*;
pub use shutdown::{ShutdownReport, ShutdownState};
pub use slice_runtimes::{AgentsRuntime, MemoryRuntime, WebBridgeRuntime};

#[cfg(any(test, feature = "test-support"))]
pub mod test_env;

#[cfg(test)]
pub use crate::application::test_asset_service::{
    current_process_runtime, install_process_runtime,
};
#[cfg(test)]
pub use crate::application::test_asset_service::{AppHost, AppRuntime, RuntimeRole};

#[cfg(test)]
mod tests;
