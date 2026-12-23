pub mod scanner;
pub mod target_catalog;

pub use asset_core::contracts::infra_error as error;
pub use asset_core::contracts::{InfraError, InfraResult};
pub use asset_core::host::{filesystem, host_filesystem, host_process, http_client, path_utils};
pub use asset_core::runtime;
pub use asset_core::runtime::app_registry;
pub use asset_core::tasks;

#[allow(unused_imports)]
pub use scanner::*;
#[allow(unused_imports)]
pub use target_catalog::*;

#[cfg(test)]
#[path = "skill_paths_tests.rs"]
mod skill_paths_tests;
