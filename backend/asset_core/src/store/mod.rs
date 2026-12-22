use sqlx::SqlitePool;

pub mod accounts;
pub mod catalog;
pub mod codec;
pub(crate) mod conversation_subagent_fold;
pub(crate) mod conversation_turn_identity;
pub mod conversations;
pub mod database;
pub mod database_pool;
pub mod error;
pub mod icons;
pub mod memory;
pub mod mounting;
pub mod path_codec;
pub(crate) mod path_convergence;
pub mod plugin_enablements;
pub mod query_helpers;
pub mod sql;
pub mod sql_system;
pub mod state_revisions;
pub mod system;
pub mod web_companion;

pub use accounts::*;
pub use catalog::*;
pub use codec::*;
#[allow(ambiguous_glob_reexports)] // 同名项由多个 glob 同时导出，消费方走显式路径
pub use conversations::*;
pub use database::{
    open_migrated_pool_with_hooks, MigrationHook, MigrationHookFuture,
};
pub use database_pool::{
    begin_immediate, begin_immediate_on_connection, begin_immediate_with_retry,
    begin_read_snapshot, begin_read_snapshot_on_connection, open_migrated_database_with_hooks,
    open_readonly_database, run_idle_maintenance_on_write_pool, Database, DatabasePoolProfile,
    IdleMaintenanceReport,
};

/// 默认迁移入口：组合 conversations 业务迁移钩子。
pub async fn open_migrated_pool(db_path: &std::path::Path) -> StoreResult<SqlitePool> {
    database::open_migrated_pool_with_hooks(db_path, &[&conversations::ConversationsMigrationHook])
        .await
}

/// 默认迁移入口：组合 conversations 业务迁移钩子。
pub async fn open_migrated_database(
    db_path: &std::path::Path,
    profile: DatabasePoolProfile,
) -> StoreResult<Database> {
    database_pool::open_migrated_database_with_hooks(
        db_path,
        profile,
        &[&conversations::ConversationsMigrationHook],
    )
    .await
}
pub use error::*;
pub use icons::*;
pub use memory::*;
pub use mounting::*;
pub use path_codec::*;
pub use plugin_enablements::*;
pub use query_helpers::{
    count_rows as count_rows_sqlx, latest_scan_status as latest_scan_status_sqlx,
};
pub use sql::*;
pub use state_revisions::{bump_state_revision_sqlx, load_state_revisions_sqlx};
pub use system::*;
pub use web_companion::*;

#[cfg(any(test, feature = "test-support"))]
pub(crate) mod test_support;

#[cfg(test)]
#[path = "migrations_254_tests.rs"]
mod migrations_254_tests;

#[cfg(test)]
#[path = "migrations_389_tests.rs"]
mod migrations_389_tests;

#[cfg(test)]
#[path = "migrations_476_tests.rs"]
mod migrations_476_tests;

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
