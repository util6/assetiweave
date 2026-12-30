use crate::contracts::database_space::DatabaseSpaceReclaimReport;
use crate::contracts::{InfraError, InfraResult};
use crate::maintenance::sqlite_space::{
    is_busy, read_database_space_health, reclaim_incremental_database_space_sync,
    DatabaseSpaceReclaimOptions, AUTO_VACUUM_INCREMENTAL,
};
use rusqlite::{Connection, OpenFlags};
use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use super::runner::SpaceReclaimSummary;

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

/// 快照生成的并发参数。生产路径使用 [`SnapshotPolicy::default`]；
/// 测试可注入更短的超时，避免真实锁竞态测试被 5s `busy_timeout` 拖慢。
#[derive(Debug, Clone, Copy)]
pub(super) struct SnapshotPolicy {
    pub(super) busy_timeout: Duration,
    pub(super) retry_delays: [Duration; VACUUM_RETRY_DELAYS.len()],
}

impl Default for SnapshotPolicy {
    fn default() -> Self {
        Self {
            busy_timeout: VACUUM_BUSY_TIMEOUT,
            retry_delays: VACUUM_RETRY_DELAYS,
        }
    }
}

pub(super) struct SnapshotOutcome {
    pub(super) compacted: bool,
    pub(super) degraded_reason: Option<String>,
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

pub(super) fn verify_sqlite_snapshot(path: &Path) -> InfraResult<()> {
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

pub(super) fn snapshot_sqlite_database(
    db_path: &Path,
    target_path: &Path,
    policy: &SnapshotPolicy,
) -> InfraResult<SnapshotOutcome> {
    // In-Process CLI / Shutdown Infrastructure Path: VACUUM INTO needs a short-lived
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
pub(super) fn reclaim_snapshot_space(db_path: &Path) -> Option<SpaceReclaimSummary> {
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
            reclaim_incremental_database_space_sync(&path, &options)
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

fn temporary_target_path(target_path: &Path) -> PathBuf {
    target_path.with_extension("db.tmp")
}
