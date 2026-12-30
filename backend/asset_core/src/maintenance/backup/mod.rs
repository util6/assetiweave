//! In-Process CLI / Shutdown Infrastructure Path.
//!
//! This module intentionally owns an independent Tokio runtime and SQLite
//! pool because it may run while the resident `AppRuntime` is closing or
//! before it has been created. It is a database close/recovery exception, not
//! a pattern for ordinary Application Service work.
//!
//! # 降级可观测性（红线）
//!
//! 快照优先走 `VACUUM main INTO`（产出的副本已紧实）；只有并发写锁导致
//! `VACUUM INTO` 失败时才退回 `checkpoint_and_copy`（未紧实的原始文件复制）。
//! 降级**必须**同时出现在结构化返回值（`compacted` / `degraded_reason` /
//! `degraded`）与 `warn` 级诊断日志中，禁止静默成功。两条路径都失败时保持
//! `InfraError` 语义，绝不返回部分成功。

mod retention;
mod runner;
mod snapshot;

pub use retention::{
    apply_backup_retention, BackupRetentionPolicy, BackupRetentionReport,
    DEFAULT_MAX_MANAGED_BYTES, DEFAULT_MAX_MANAGED_FILES, MANAGED_BACKUP_PREFIX,
    MANAGED_BACKUP_SUFFIX,
};
pub use runner::{
    backup_database_from_settings_value, backup_database_to_directories,
    configured_backup_directories, DatabaseBackupError, DatabaseBackupReport, DatabaseBackupTarget,
    SpaceReclaimSummary,
};
