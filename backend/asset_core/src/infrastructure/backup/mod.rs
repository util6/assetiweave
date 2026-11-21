//! OneShot / Shutdown Infrastructure Path.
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

use crate::backend::domain::system::database_space::{
    DatabaseSpaceReclaimReport, DatabaseSpaceVacuumMode,
};
use crate::backend::infrastructure::path_utils::{default_database_backup_root, expand_path};
use crate::backend::infrastructure::sqlite_space::{
    is_busy, read_database_space_health, reclaim_database_space, DatabaseSpaceReclaimOptions,
    AUTO_VACUUM_INCREMENTAL,
};
use crate::backend::infrastructure::{InfraError, InfraResult};
use chrono::Utc;
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};
use uuid::Uuid;

const DATA_BACKUP_SETTINGS_KEY: &str = "dataBackup";
const CUSTOM_DIRECTORY_KEY: &str = "customDirectory";

mod retention;

pub use retention::{
    apply_backup_retention, BackupRetentionPolicy, BackupRetentionReport,
    DEFAULT_MAX_MANAGED_BYTES, DEFAULT_MAX_MANAGED_FILES, MANAGED_BACKUP_PREFIX,
    MANAGED_BACKUP_SUFFIX,
};
/// `VACUUM INTO` 独立连接的 `busy_timeout`。
const VACUUM_BUSY_TIMEOUT: Duration = Duration::from_secs(5);
/// `SQLITE_BUSY` / `database is locked` 的退避重试间隔，共 3 次重试。
const VACUUM_RETRY_DELAYS: [Duration; 3] = [
    Duration::from_millis(200),
    Duration::from_millis(600),
    Duration::from_millis(1800),
];
/// 备份后空间回收的连接级 `busy_timeout`：best-effort，不长时间等待写锁。
const RECLAIM_BUSY_TIMEOUT: Duration = Duration::from_secs(1);
/// 备份后空间回收的渐进步数预算。
const RECLAIM_MAX_STEPS: u32 = 16;
/// 备份后空间回收的总时长预算。
const RECLAIM_MAX_DURATION: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DatabaseBackupReport {
    pub database_path: String,
    pub targets: Vec<DatabaseBackupTarget>,
    pub errors: Vec<DatabaseBackupError>,
    /// 任一目标降级为未紧实的原始文件复制时为 `true`。
    pub degraded: bool,
    /// 备份成功后的 best-effort 空间回收摘要；未执行或失败时为 `None`。
    pub space_reclaim: Option<SpaceReclaimSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DatabaseBackupTarget {
    pub directory: String,
    pub backup_path: String,
    /// `VACUUM INTO` 成功为 `true`；`checkpoint_and_copy` 兜底为 `false`。
    pub compacted: bool,
    /// 兜底时记录原始 `VACUUM INTO` 错误（含错误类别）。
    pub degraded_reason: Option<String>,
    /// 该目录本次的托管备份留存结果（外部副本只统计、不删除）。
    pub retention: BackupRetentionReport,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DatabaseBackupError {
    pub directory: String,
    pub message: String,
}

/// 备份后空间回收摘要，投影自 [`DatabaseSpaceReclaimReport`] 的诊断口径。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SpaceReclaimSummary {
    pub vacuum_mode: DatabaseSpaceVacuumMode,
    pub pages_before: i64,
    pub pages_after: i64,
    pub freelist_before: i64,
    pub freelist_after: i64,
    pub bytes_before: i64,
    pub bytes_after: i64,
    pub degraded: bool,
    pub degraded_reason: Option<String>,
    pub duration_ms: u64,
}

impl From<&DatabaseSpaceReclaimReport> for SpaceReclaimSummary {
    fn from(report: &DatabaseSpaceReclaimReport) -> Self {
        Self {
            vacuum_mode: report.vacuum_mode,
            pages_before: report.pages_before,
            pages_after: report.pages_after,
            freelist_before: report.freelist_before,
            freelist_after: report.freelist_after,
            bytes_before: report.bytes_before,
            bytes_after: report.bytes_after,
            degraded: report.degraded,
            degraded_reason: report.degraded_reason.clone(),
            duration_ms: report.duration_ms,
        }
    }
}

/// 快照生成的并发参数。生产路径使用 [`SnapshotPolicy::default`]；
/// 测试可注入更短的超时，避免真实锁竞态测试被 5s `busy_timeout` 拖慢。
#[derive(Debug, Clone, Copy)]
struct SnapshotPolicy {
    busy_timeout: Duration,
    retry_delays: [Duration; VACUUM_RETRY_DELAYS.len()],
}

impl Default for SnapshotPolicy {
    fn default() -> Self {
        Self {
            busy_timeout: VACUUM_BUSY_TIMEOUT,
            retry_delays: VACUUM_RETRY_DELAYS,
        }
    }
}

struct SnapshotOutcome {
    compacted: bool,
    degraded_reason: Option<String>,
}

/// `VACUUM INTO` 的失败分类：只有并发类错误值得重试。
enum VacuumFailure {
    Busy(rusqlite::Error),
    Fatal(rusqlite::Error),
}

impl VacuumFailure {
    fn describe(&self) -> String {
        match self {
            Self::Busy(error) => format!("VACUUM INTO failed (busy): {error}"),
            Self::Fatal(error) => format!("VACUUM INTO failed (fatal): {error}"),
        }
    }
}

pub fn backup_database_from_settings_value(
    db_path: &Path,
    settings: &Value,
) -> InfraResult<DatabaseBackupReport> {
    let default_root = default_database_backup_root()?;
    let directories = configured_backup_directories(default_root, settings)?;
    backup_database_to_directories(db_path, &directories)
}

pub fn configured_backup_directories(
    default_root: PathBuf,
    settings: &Value,
) -> InfraResult<Vec<PathBuf>> {
    let mut seen = BTreeSet::new();
    let mut directories = Vec::new();
    push_unique_path(&mut directories, &mut seen, default_root);

    if let Some(custom_directory) = custom_backup_directory(settings) {
        push_unique_path(&mut directories, &mut seen, expand_path(custom_directory)?);
    }

    Ok(directories)
}

pub fn backup_database_to_directories(
    db_path: &Path,
    directories: &[PathBuf],
) -> InfraResult<DatabaseBackupReport> {
    backup_database_to_directories_with_policy(db_path, directories, &SnapshotPolicy::default())
}

fn backup_database_to_directories_with_policy(
    db_path: &Path,
    directories: &[PathBuf],
    policy: &SnapshotPolicy,
) -> InfraResult<DatabaseBackupReport> {
    if !db_path.is_file() {
        return Err(InfraError::NotFound(format!(
            "database file does not exist: {}",
            db_path.display()
        )));
    }

    let file_name = backup_file_name();
    let mut targets = Vec::new();
    let mut errors = Vec::new();

    for directory in directories {
        match backup_database_to_directory(db_path, directory, &file_name, policy) {
            Ok(target) => targets.push(target),
            Err(message) => errors.push(DatabaseBackupError {
                directory: directory.to_string_lossy().to_string(),
                message: message.to_string(),
            }),
        }
    }

    if targets.is_empty() {
        return Err(InfraError::External(if errors.is_empty() {
            "no database backup target directories configured".to_string()
        } else {
            errors
                .iter()
                .map(|error| format!("{}: {}", error.directory, error.message))
                .collect::<Vec<_>>()
                .join("; ")
        }));
    }

    let degraded = targets.iter().any(|target| !target.compacted);
    // 快照已安全落盘，随后的空间回收是 best-effort：失败只告警，不影响备份结果。
    let space_reclaim = reclaim_snapshot_space(db_path);

    Ok(DatabaseBackupReport {
        database_path: db_path.to_string_lossy().to_string(),
        targets,
        errors,
        degraded,
        space_reclaim,
    })
}

fn backup_database_to_directory(
    db_path: &Path,
    directory: &Path,
    file_name: &str,
    policy: &SnapshotPolicy,
) -> InfraResult<DatabaseBackupTarget> {
    ensure_backup_directory(directory)?;
    let target_path = directory.join(file_name);
    let outcome = snapshot_sqlite_database(db_path, &target_path, policy)?;
    if let Err(error) = verify_sqlite_snapshot(&target_path) {
        fs::remove_file(&target_path).ok();
        return Err(error);
    }
    let retention = enforce_backup_retention(directory);
    Ok(DatabaseBackupTarget {
        directory: directory.to_string_lossy().to_string(),
        backup_path: target_path.to_string_lossy().to_string(),
        compacted: outcome.compacted,
        degraded_reason: outcome.degraded_reason,
        retention,
    })
}

/// 备份落盘后在该目录执行一次留存清理。
///
/// 留存是备份完成后的收尾动作：任何失败都只告警，绝不让已经成功落盘的备份
/// 变成失败；失败时返回空报告，界面据此认为"本次未做淘汰"。
fn enforce_backup_retention(directory: &Path) -> BackupRetentionReport {
    match apply_backup_retention(directory, &BackupRetentionPolicy::default()) {
        Ok(report) => {
            if report.removed_anything() {
                tracing::info!(
                    directory = %directory.display(),
                    removed_files = report.removed_files.len(),
                    removed_bytes = report.removed_bytes,
                    kept_files = report.kept_files,
                    "managed database backups trimmed by retention policy"
                );
            }
            report
        }
        Err(error) => {
            tracing::warn!(
                error = %error,
                directory = %directory.display(),
                "database backup retention failed; existing managed backups were left untouched"
            );
            BackupRetentionReport::default()
        }
    }
}

fn verify_sqlite_snapshot(path: &Path) -> InfraResult<()> {
    let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(InfraError::external)?;
    let result = connection
        .query_row("PRAGMA quick_check", [], |row| row.get::<_, String>(0))
        .map_err(InfraError::external)?;
    if result == "ok" {
        return Ok(());
    }
    Err(InfraError::Validation(format!(
        "database backup verification failed for {}: {result}",
        path.display()
    )))
}

fn ensure_backup_directory(directory: &Path) -> InfraResult<()> {
    if directory.exists() && !directory.is_dir() {
        return Err(InfraError::Conflict(format!(
            "database backup target is not a directory: {}",
            directory.display()
        )));
    }
    fs::create_dir_all(directory).map_err(InfraError::external)?;
    Ok(())
}

fn snapshot_sqlite_database(
    db_path: &Path,
    target_path: &Path,
    policy: &SnapshotPolicy,
) -> InfraResult<SnapshotOutcome> {
    // OneShot / Shutdown Infrastructure Path: VACUUM INTO needs a short-lived
    // independent connection so the resident pool can be closing safely.
    let temp_path = temporary_target_path(target_path);
    if temp_path.exists() {
        fs::remove_file(&temp_path).map_err(InfraError::external)?;
    }

    let degraded_reason = match vacuum_into_with_retry(db_path, &temp_path, policy) {
        Ok(()) => None,
        Err(failure) => {
            fs::remove_file(&temp_path).ok();
            let vacuum_error = failure.describe();
            tracing::warn!(
                backup_path = %target_path.display(),
                vacuum_error = %vacuum_error,
                fallback = "checkpoint_and_copy",
                "SQLite VACUUM INTO failed; falling back to an uncompacted copy"
            );
            if let Err(copy_error) = checkpoint_and_copy(db_path, &temp_path) {
                fs::remove_file(&temp_path).ok();
                return Err(InfraError::External(format!(
                    "SQLite snapshot failed: {vacuum_error}; fallback copy failed: {copy_error}"
                )));
            }
            Some(vacuum_error)
        }
    };

    if let Err(error) = fs::rename(&temp_path, target_path) {
        fs::remove_file(&temp_path).ok();
        return Err(InfraError::external(error));
    }

    Ok(SnapshotOutcome {
        compacted: degraded_reason.is_none(),
        degraded_reason,
    })
}

/// `VACUUM INTO`：仅在并发类错误上按退避重试，非并发错误立即放弃。
fn vacuum_into_with_retry(
    db_path: &Path,
    target_path: &Path,
    policy: &SnapshotPolicy,
) -> Result<(), VacuumFailure> {
    let mut retries = 0;
    loop {
        match vacuum_into(db_path, target_path, policy.busy_timeout) {
            Ok(()) => return Ok(()),
            Err(error) if is_busy(&error) => {
                let Some(delay) = policy.retry_delays.get(retries) else {
                    return Err(VacuumFailure::Busy(error));
                };
                thread::sleep(*delay);
                retries += 1;
            }
            Err(error) => return Err(VacuumFailure::Fatal(error)),
        }
    }
}

fn vacuum_into(db_path: &Path, target_path: &Path, busy_timeout: Duration) -> rusqlite::Result<()> {
    let target = target_path.to_string_lossy().to_string();
    let conn = Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.busy_timeout(busy_timeout)?;
    conn.execute("VACUUM main INTO ?1", rusqlite::params![target])?;
    Ok(())
}

fn checkpoint_and_copy(db_path: &Path, target_path: &Path) -> InfraResult<()> {
    // 兜底副本的价值在于"锁竞争下仍能落盘"。此时 checkpoint 本身也会被同一把锁
    // 挡住：rollback journal 模式下主文件已是完整一致快照，直接复制即可；WAL 模式
    // 下无法折叠 WAL，副本可能缺少最新事务，但该副本已被标记为降级。
    match checkpoint_database(db_path) {
        Ok(()) => {}
        Err(error) if is_busy(&error) => {
            tracing::warn!(
                error = %error,
                fallback = "checkpoint_and_copy",
                "SQLite WAL checkpoint skipped because the database is locked; copying the main file as-is"
            );
        }
        Err(error) => return Err(InfraError::external(error)),
    }
    fs::copy(db_path, target_path).map_err(InfraError::external)?;
    Ok(())
}

fn checkpoint_database(db_path: &Path) -> rusqlite::Result<()> {
    let conn = Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
}

/// 备份成功后在源库上执行一次有界、best-effort 的空间回收。
///
/// 调用方是同步上下文（桌面端关闭钩子 / CLI 维护），且可能已运行在任意 tokio
/// 运行时内（包括 `current_thread` 测试运行时）。因此回收固定跑在独立线程自建
/// 的 `current_thread` 运行时上：既避免 `block_in_place` 在单线程运行时 panic，
/// 也不占用调用方运行时的工作线程。任何失败只告警，返回 `None`。
/// 备份成功后在源库上执行一次有界、best-effort 的**渐进**空间回收。
///
/// 只做 `incremental_vacuum`：备份路径绝不触发 `auto_vacuum` 引导那次全量
/// `VACUUM`（那会把整库重写一遍，可能让关闭钩子卡住数十秒）。库若尚未处于
/// `INCREMENTAL` 模式，这里直接跳过，交由显式维护入口（`aiwc c data compact`）
/// 完成引导。
///
/// 调用方是同步上下文（桌面端关闭钩子 / CLI 维护），且可能已运行在任意 tokio
/// 运行时内（包括 `current_thread` 测试运行时）。因此回收固定跑在独立线程自建
/// 的 `current_thread` 运行时上：既避免 `block_in_place` 在单线程运行时 panic，
/// 也不占用调用方运行时的工作线程。任何失败只告警，返回 `None`。
fn reclaim_snapshot_space(db_path: &Path) -> Option<SpaceReclaimSummary> {
    let health = match read_database_space_health(db_path) {
        Ok(health) => health,
        Err(error) => {
            tracing::warn!(
                error = %error,
                "post-backup database space probe failed; skipping space reclaim"
            );
            return None;
        }
    };
    if health.auto_vacuum_mode != AUTO_VACUUM_INCREMENTAL {
        tracing::debug!(
            auto_vacuum_mode = health.auto_vacuum_mode,
            "database is not in incremental auto_vacuum mode; backup path leaves bootstrapping to the explicit maintenance entry"
        );
        return None;
    }
    let options = DatabaseSpaceReclaimOptions {
        max_steps: RECLAIM_MAX_STEPS,
        max_duration: RECLAIM_MAX_DURATION,
        busy_timeout: RECLAIM_BUSY_TIMEOUT,
        ..DatabaseSpaceReclaimOptions::default()
    };
    let path = db_path.to_path_buf();
    let worker = thread::Builder::new()
        .name("assetiweave-backup-space-reclaim".to_string())
        .spawn(move || -> InfraResult<DatabaseSpaceReclaimReport> {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(InfraError::external)?;
            runtime.block_on(reclaim_database_space(&path, &options))
        });
    let handle = match worker {
        Ok(handle) => handle,
        Err(error) => {
            tracing::warn!(
                error = %error,
                "failed to spawn post-backup database space reclaim thread"
            );
            return None;
        }
    };
    match handle.join() {
        Ok(Ok(report)) => Some(SpaceReclaimSummary::from(&report)),
        Ok(Err(error)) => {
            tracing::warn!(
                error = %error,
                "post-backup database space reclaim failed; backup result is unaffected"
            );
            None
        }
        Err(_) => {
            tracing::warn!(
                "post-backup database space reclaim thread panicked; backup result is unaffected"
            );
            None
        }
    }
}

fn backup_file_name() -> String {
    let timestamp = Utc::now().format("%Y%m%d-%H%M%S-%3f");
    let suffix = Uuid::new_v4().to_string();
    format!("assetiweave-app-{timestamp}-{}.db", &suffix[..8])
}

fn temporary_target_path(target_path: &Path) -> PathBuf {
    target_path.with_extension("db.tmp")
}

fn custom_backup_directory(settings: &Value) -> Option<&str> {
    settings
        .get(DATA_BACKUP_SETTINGS_KEY)?
        .get(CUSTOM_DIRECTORY_KEY)?
        .as_str()
        .map(str::trim)
        .filter(|path| !path.is_empty())
}

fn push_unique_path(paths: &mut Vec<PathBuf>, seen: &mut BTreeSet<String>, path: PathBuf) {
    let key = path.to_string_lossy().to_string();
    if seen.insert(key) {
        paths.push(path);
    }
}

#[cfg(test)]
mod tests;
