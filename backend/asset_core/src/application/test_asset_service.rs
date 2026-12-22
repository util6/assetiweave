//! Test-only in-crate assembly of the `asset_service` composition root.
//!
//! `asset_core` unit tests construct `AppService` with types defined in this
//! crate. Cargo allows dev-dependency cycles, but that compiles a second
//! `asset_core` instance and breaks type identity, so the composition-root
//! sources are compiled into the test build of this crate via `#[path]`.

#[path = "../../../asset_service/src/bootstrap.rs"]
mod bootstrap;
#[path = "../../../asset_service/src/database_space.rs"]
mod database_space;
#[path = "../../../asset_service/src/delegates/mod.rs"]
mod delegates;
#[path = "../../../asset_service/src/host.rs"]
mod host;
#[path = "../../../asset_service/src/service.rs"]
mod service;
#[path = "../../../asset_service/src/settings.rs"]
mod settings;
#[path = "../../../asset_service/src/shutdown.rs"]
mod shutdown;
#[path = "../../../asset_service/src/state_revisions.rs"]
mod state_revisions;
#[path = "../../../asset_service/src/system.rs"]
mod system;
#[path = "../../../asset_service/src/task_retry.rs"]
mod task_retry;
#[path = "../../../asset_service/src/tasks_public.rs"]
mod tasks_public;
#[path = "../../../asset_service/src/workbench/mod.rs"]
pub mod workbench;

pub use host::{
    current_process_runtime, install_process_runtime, AppHost, AppRuntime, RuntimeRole,
};
pub use service::AppService;
