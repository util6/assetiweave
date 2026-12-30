//! SQLite 连接池、迁移执行与事务原语内核（ADR-0029）。

pub mod backup_repo;
pub mod codec;
pub mod database;
pub mod database_pool;
pub mod error;
pub mod path_codec;
pub(crate) mod path_convergence;
pub mod plugin_enablements;
pub mod settings_repo;
pub mod state_revisions;

pub use backup_repo::*;
pub use codec::*;
pub use database::{
    open_migrated_pool, open_migrated_pool_with_hooks, MigrationHook, MigrationHookFuture,
    SourceIdRebindHook,
};
#[cfg(any(test, feature = "test-support"))]
pub use database_pool::connect_read_pool;
pub use database_pool::{
    begin_immediate, begin_immediate_on_connection, begin_immediate_with_retry,
    begin_read_snapshot, begin_read_snapshot_on_connection, open_migrated_database,
    open_migrated_database_with_hooks, open_readonly_database, run_idle_maintenance_on_write_pool,
    Database, DatabasePoolProfile, IdleMaintenanceReport,
};
pub use error::*;
pub use path_codec::*;
pub use plugin_enablements::*;
pub use settings_repo::*;
pub use state_revisions::{bump_state_revision_sqlx, load_state_revisions_sqlx};

#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

#[cfg(test)]
#[path = "migrations_254_tests.rs"]
mod migrations_254_tests;
