//! 零业务 `KernelRuntime`、运行时配置、设置快照与停机门闸（ADR-0029）。

pub mod app_registry;
pub mod app_settings;
pub mod app_settings_canonical;
pub mod app_settings_io;
pub mod config;
pub mod kernel_runtime;
pub mod settings_persistence;
pub mod shutdown;
pub mod storage_migration;

#[cfg(any(test, feature = "test-support"))]
pub mod test_env;

#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

#[allow(unused_imports)]
pub use crate::contracts::{InfraError, InfraResult};
pub use app_registry::*;
pub use app_settings::*;
pub use config::RuntimeConfig;
pub use kernel_runtime::KernelRuntime;
pub use settings_persistence::*;
pub use shutdown::{ShutdownReport, ShutdownState};
pub use storage_migration::*;

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod tests;
