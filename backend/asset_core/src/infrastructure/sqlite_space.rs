//! 受控的 SQLite 主库空间紧实契约（`auto_vacuum = INCREMENTAL` + `freelist` 健康指标）。
//!
//! # 触发边界（红线）
//!
//! 空间紧实会重建整库或反复截断空闲页，属于**显式维护动作**，只能由以下入口触发：
//!
//! 1. [`AppService`](crate::backend::application::AppService) 的显式整理任务
//!    （`application::maintenance`）；
//! 2. 备份流水线（备份前收敛库体积）；
//! 3. 显式 CLI 维护命令。
//!
//! 严禁把它挂到 CLI 启动、每次状态读取、每次数据库迁移或任何高频热路径上，
//! 也不得在持有应用全局锁时执行——调用方必须先释放锁再进入本模块。
//!
//! # 并发卫生
//!
//! 所有连接显式设置 `PRAGMA busy_timeout`（默认 5s）；全量 `VACUUM` 遇
//! `SQLITE_BUSY` 按指数退避重试至少 3 次，仍失败才判定为降级而不是直接报错。
//! 渐进回收每步都是独立的自动提交事务，步与步之间 `yield_now()`，避免长事务独占。

use crate::backend::domain::system::database_space::{
    DatabaseSpaceHealth, DatabaseSpaceReclaimReport, DatabaseSpaceVacuumMode,
};
use crate::backend::infrastructure::{InfraError, InfraResult};
use rusqlite::{Connection, ErrorCode, OpenFlags};
use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

/// 渐进回收的默认单步页数。
pub const DEFAULT_STEP_PAGES: u32 = 2000;
/// 渐进回收的默认最大步数（兜底预算，避免无限循环）。
pub const DEFAULT_MAX_STEPS: u32 = 64;
/// 渐进回收的默认总时长上限。
pub const DEFAULT_MAX_DURATION: Duration = Duration::from_secs(30);
/// 默认 `freelist_count` 回收阈值：低于该值即视为收敛。
pub const DEFAULT_FREELIST_THRESHOLD: i64 = 0;
/// 连接级 `busy_timeout` 下限，契约要求 ≥ 5s。
pub const DEFAULT_BUSY_TIMEOUT: Duration = Duration::from_secs(5);
/// `VACUUM` 遇 `SQLITE_BUSY` 的最小重试次数。
pub const DEFAULT_VACUUM_ATTEMPTS: u32 = 3;
/// `PRAGMA auto_vacuum` 的 INCREMENTAL 模式值。
pub const AUTO_VACUUM_INCREMENTAL: i64 = 2;

/// 可注入的可用磁盘空间探测（字节）。默认使用 `statvfs`；注入点仅用于受限环境与测试。
pub type DiskSpaceProbe = fn(&Path) -> Option<u64>;

/// 空间整理预算与并发参数。
#[derive(Debug, Clone)]
pub struct DatabaseSpaceReclaimOptions {
    pub step_pages: u32,
    pub max_steps: u32,
    pub max_duration: Duration,
    pub freelist_threshold: i64,
    pub busy_timeout: Duration,
    pub vacuum_attempts: u32,
    /// 显式覆盖可用磁盘探测；`None` 时使用平台探测。
    pub disk_space_probe: Option<DiskSpaceProbe>,
}

impl Default for DatabaseSpaceReclaimOptions {
    fn default() -> Self {
        Self {
            step_pages: DEFAULT_STEP_PAGES,
            max_steps: DEFAULT_MAX_STEPS,
            max_duration: DEFAULT_MAX_DURATION,
            freelist_threshold: DEFAULT_FREELIST_THRESHOLD,
            busy_timeout: DEFAULT_BUSY_TIMEOUT,
            vacuum_attempts: DEFAULT_VACUUM_ATTEMPTS,
            disk_space_probe: None,
        }
    }
}

/// 采集主库空间健康指标。
///
/// 只读观测，不做任何紧实动作；但仍属维护观测口径，不得挂在启动或热读路径上。
pub fn read_database_space_health(db_path: &Path) -> InfraResult<DatabaseSpaceHealth> {
    ensure_database_file(db_path)?;
    let conn = open_space_connection(db_path)?;
    let page_size: i64 = pragma_i64(&conn, "page_size")?;
    let page_count: i64 = pragma_i64(&conn, "page_count")?;
    let freelist_count: i64 = pragma_i64(&conn, "freelist_count")?;
    let auto_vacuum_mode: i64 = pragma_i64(&conn, "auto_vacuum")?;
    let journal_mode: String = conn
        .pragma_query_value(None, "journal_mode", |row| row.get(0))
        .map_err(InfraError::external)?;
    drop(conn);

    Ok(DatabaseSpaceHealth::from_pragmas(
        page_size,
        page_count,
        freelist_count,
        database_disk_bytes(db_path)?,
        auto_vacuum_mode,
        journal_mode,
    ))
}

/// 执行一次受控的空间紧实。
///
/// 决策顺序：
/// 1. `freelist_count <= threshold`：无空洞，直接 `skipped`（**不引导**全量 `VACUUM`）；
/// 2. `auto_vacuum != INCREMENTAL`：先检查可用磁盘空间，再设置 `INCREMENTAL` 并执行
///    唯一一次全量 `VACUUM`；
/// 3. 已是 INCREMENTAL：分步 `PRAGMA incremental_vacuum(N)` 渐进回收。
///
/// 只有环境受限（磁盘不足 / 持续 `SQLITE_BUSY`）才会返回 `degraded = true`，
/// 其余情况要么完成回收，要么把真实错误上抛。
pub async fn reclaim_database_space(
    db_path: &Path,
    options: &DatabaseSpaceReclaimOptions,
) -> InfraResult<DatabaseSpaceReclaimReport> {
    let started = Instant::now();
    let path = db_path.to_path_buf();
    let before = run_blocking(move || read_database_space_health(&path)).await?;

    if before.freelist_count <= options.freelist_threshold {
        return Ok(build_report(
            &before,
            &before,
            DatabaseSpaceVacuumMode::Skipped,
            None,
            started,
        ));
    }

    if before.auto_vacuum_mode == AUTO_VACUUM_INCREMENTAL {
        let _remaining = run_incremental_vacuum(db_path, options, before.freelist_count).await?;
        let after = measure_after(db_path).await?;
        return Ok(build_report(
            &before,
            &after,
            DatabaseSpaceVacuumMode::Incremental,
            None,
            started,
        ));
    }

    let required = before.database_bytes.max(0) as u64;
    let available = resolve_available_bytes(options, db_path);
    if let Some(available) = available {
        if available < required {
            let reason = format!(
                "可用磁盘空间不足，无法执行全量 VACUUM：需要约 {required} 字节，当前可用 {available} 字节"
            );
            return Ok(build_report(
                &before,
                &before,
                DatabaseSpaceVacuumMode::Skipped,
                Some(reason),
                started,
            ));
        }
    }

    let vacuum_path = db_path.to_path_buf();
    let busy_timeout = options.busy_timeout;
    let attempts = options.vacuum_attempts.max(DEFAULT_VACUUM_ATTEMPTS);
    let bootstrap =
        run_blocking(move || bootstrap_incremental_mode(&vacuum_path, busy_timeout, attempts))
            .await;
    match bootstrap {
        Ok(()) => {
            let after = measure_after(db_path).await?;
            Ok(build_report(
                &before,
                &after,
                DatabaseSpaceVacuumMode::Full,
                None,
                started,
            ))
        }
        // 持续 BUSY：按契约判定为降级，而不是让整条维护任务失败。
        Err(InfraError::Conflict(reason)) => Ok(build_report(
            &before,
            &before,
            DatabaseSpaceVacuumMode::Skipped,
            Some(reason),
            started,
        )),
        Err(error) => Err(error),
    }
}

/// 分步渐进回收，返回最后一次观测到的 `freelist_count`。
async fn run_incremental_vacuum(
    db_path: &Path,
    options: &DatabaseSpaceReclaimOptions,
    mut freelist: i64,
) -> InfraResult<i64> {
    let started = Instant::now();
    let mut steps = 0u32;
    while steps < options.max_steps
        && started.elapsed() < options.max_duration
        && freelist > options.freelist_threshold
    {
        let path = db_path.to_path_buf();
        let pages = options.step_pages.max(1);
        let busy_timeout = options.busy_timeout;
        let attempts = options.vacuum_attempts.max(DEFAULT_VACUUM_ATTEMPTS);
        freelist =
            run_blocking(move || incremental_vacuum_step(&path, pages, busy_timeout, attempts))
                .await?;
        steps += 1;
        // 每步都是独立自动提交事务，这里让出执行权，避免独占写锁。
        tokio::task::yield_now().await;
    }
    Ok(freelist)
}

/// 同步执行有界的渐进空间回收（专供备份工作线程调用，不触发全量 `VACUUM` 引导，也不依赖 Tokio 运行时）。
pub fn reclaim_incremental_database_space_sync(
    db_path: &Path,
    options: &DatabaseSpaceReclaimOptions,
) -> InfraResult<DatabaseSpaceReclaimReport> {
    let started = Instant::now();
    let before = read_database_space_health(db_path)?;
    if before.freelist_count <= options.freelist_threshold
        || before.auto_vacuum_mode != AUTO_VACUUM_INCREMENTAL
    {
        return Ok(build_report(
            &before,
            &before,
            DatabaseSpaceVacuumMode::Skipped,
            None,
            started,
        ));
    }
    let mut freelist = before.freelist_count;
    let pages = options.step_pages.max(1);
    let attempts = options.vacuum_attempts.max(DEFAULT_VACUUM_ATTEMPTS);
    let mut steps = 0u32;
    while steps < options.max_steps
        && started.elapsed() < options.max_duration
        && freelist > options.freelist_threshold
    {
        freelist = incremental_vacuum_step(db_path, pages, options.busy_timeout, attempts)?;
        steps += 1;
        thread::yield_now();
    }
    checkpoint_if_wal(db_path)?;
    let after = read_database_space_health(db_path)?;
    Ok(build_report(
        &before,
        &after,
        DatabaseSpaceVacuumMode::Incremental,
        None,
        started,
    ))
}

async fn measure_after(db_path: &Path) -> InfraResult<DatabaseSpaceHealth> {
    let path = db_path.to_path_buf();
    run_blocking(move || {
        checkpoint_if_wal(&path)?;
        read_database_space_health(&path)
    })
    .await
}

fn build_report(
    before: &DatabaseSpaceHealth,
    after: &DatabaseSpaceHealth,
    mode: DatabaseSpaceVacuumMode,
    degraded_reason: Option<String>,
    started: Instant,
) -> DatabaseSpaceReclaimReport {
    DatabaseSpaceReclaimReport {
        mode_before: before.auto_vacuum_mode,
        mode_after: after.auto_vacuum_mode,
        pages_before: before.page_count,
        pages_after: after.page_count,
        freelist_before: before.freelist_count,
        freelist_after: after.freelist_count,
        bytes_before: before.database_bytes,
        bytes_after: after.database_bytes,
        vacuum_mode: mode,
        degraded: degraded_reason.is_some(),
        degraded_reason,
        duration_ms: started.elapsed().as_millis() as u64,
    }
}

/// 引导 `auto_vacuum = INCREMENTAL`：设置 PRAGMA 后必须紧跟一次全量 `VACUUM` 才生效。
fn bootstrap_incremental_mode(
    db_path: &Path,
    busy_timeout: Duration,
    attempts: u32,
) -> InfraResult<()> {
    let conn = open_space_connection_with_timeout(db_path, busy_timeout)?;
    conn.execute_batch("PRAGMA auto_vacuum = INCREMENTAL;")
        .map_err(InfraError::external)?;
    retry_on_busy(attempts, || conn.execute_batch("VACUUM;"))?;
    checkpoint_if_wal_conn(&conn);
    Ok(())
}

fn incremental_vacuum_step(
    db_path: &Path,
    pages: u32,
    busy_timeout: Duration,
    attempts: u32,
) -> InfraResult<i64> {
    let conn = open_space_connection_with_timeout(db_path, busy_timeout)?;
    // `pages` 来自受控预算常量，非外部输入，直接内联为数字字面量。
    let statement = format!("PRAGMA incremental_vacuum({pages});");
    retry_on_busy(attempts, || conn.execute_batch(&statement))?;
    pragma_i64(&conn, "freelist_count")
}

fn retry_on_busy(
    attempts: u32,
    mut operation: impl FnMut() -> rusqlite::Result<()>,
) -> InfraResult<()> {
    let attempts = attempts.max(1);
    let mut last_busy: Option<rusqlite::Error> = None;
    for attempt in 0..attempts {
        match operation() {
            Ok(()) => return Ok(()),
            Err(error) if is_busy(&error) => {
                last_busy = Some(error);
                thread::sleep(Duration::from_millis(50 * (attempt as u64 + 1)));
            }
            Err(error) => return Err(InfraError::external(error)),
        }
    }
    Err(InfraError::Conflict(format!(
        "SQLite 写锁持续被占用，重试 {attempts} 次后仍为 BUSY: {}",
        last_busy
            .map(|error| error.to_string())
            .unwrap_or_else(|| "unknown".to_string())
    )))
}

/// 判断错误是否属于并发类（`SQLITE_BUSY` / `database is locked`）。
///
/// 备份快照与空间紧实共用同一条判定：两边对「可重试」的定义必须一致。
pub fn is_busy(error: &rusqlite::Error) -> bool {
    match error {
        rusqlite::Error::SqliteFailure(code, _) => matches!(
            code.code,
            ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked
        ),
        _ => false,
    }
}

fn checkpoint_if_wal(db_path: &Path) -> InfraResult<()> {
    let conn = open_space_connection(db_path)?;
    checkpoint_if_wal_conn(&conn);
    Ok(())
}

/// 把 WAL 折叠回主库，保证测量到的是真实落盘体积；失败仅记日志，不影响回收结论。
fn checkpoint_if_wal_conn(conn: &Connection) {
    let journal_mode: Option<String> = conn
        .pragma_query_value(None, "journal_mode", |row| row.get(0))
        .ok();
    if journal_mode.as_deref() != Some("wal") {
        return;
    }
    if let Err(error) = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);") {
        tracing::warn!(error = %error, "SQLite WAL checkpoint after space reclaim failed");
    }
}

fn pragma_i64(conn: &Connection, pragma: &str) -> InfraResult<i64> {
    conn.pragma_query_value(None, pragma, |row| row.get::<_, i64>(0))
        .map_err(InfraError::external)
}

fn ensure_database_file(db_path: &Path) -> InfraResult<()> {
    if db_path.is_file() {
        return Ok(());
    }
    Err(InfraError::NotFound(format!(
        "database file does not exist: {}",
        db_path.display()
    )))
}

/// 打开维护专用连接：显式 `busy_timeout`，禁止隐式建库。
fn open_space_connection(db_path: &Path) -> InfraResult<Connection> {
    open_space_connection_with_timeout(db_path, DEFAULT_BUSY_TIMEOUT)
}

fn open_space_connection_with_timeout(
    db_path: &Path,
    busy_timeout: Duration,
) -> InfraResult<Connection> {
    ensure_database_file(db_path)?;
    let conn = Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(InfraError::external)?;
    conn.busy_timeout(busy_timeout)
        .map_err(InfraError::external)?;
    Ok(conn)
}

/// 主库落盘体积：主文件 + 未折叠的 WAL（`-shm` 是共享内存索引，不计入）。
fn database_disk_bytes(db_path: &Path) -> InfraResult<i64> {
    let mut total = fs::metadata(db_path).map_err(InfraError::external)?.len() as i64;
    let wal_path = wal_path(db_path);
    if let Ok(metadata) = fs::metadata(&wal_path) {
        total += metadata.len() as i64;
    }
    Ok(total)
}

fn wal_path(db_path: &Path) -> PathBuf {
    let mut raw = db_path.as_os_str().to_os_string();
    raw.push("-wal");
    PathBuf::from(raw)
}

fn resolve_available_bytes(options: &DatabaseSpaceReclaimOptions, db_path: &Path) -> Option<u64> {
    match options.disk_space_probe {
        Some(probe) => probe(db_path),
        None => probe_available_disk_bytes(db_path),
    }
}

/// 可用磁盘空间探测；平台不支持时返回 `None`（按"无法判定"处理，不阻塞回收）。
#[cfg(unix)]
fn probe_available_disk_bytes(path: &Path) -> Option<u64> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let directory = if path.is_dir() {
        path
    } else {
        path.parent().unwrap_or_else(|| Path::new("."))
    };
    let directory = CString::new(directory.as_os_str().as_bytes()).ok()?;
    // SAFETY: `statvfs` 只读取目录路径并写入调用方提供的结构体；`stat` 已零初始化，
    // 指针在调用期间有效，失败时返回值非 0 并直接丢弃结构体内容。
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    let result = unsafe { libc::statvfs(directory.as_ptr(), &mut stat) };
    if result != 0 {
        return None;
    }
    Some((stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64))
}

#[cfg(not(unix))]
fn probe_available_disk_bytes(_path: &Path) -> Option<u64> {
    None
}

async fn run_blocking<T, F>(operation: F) -> InfraResult<T>
where
    T: Send + 'static,
    F: FnOnce() -> InfraResult<T> + Send + 'static,
{
    tokio::task::spawn_blocking(operation)
        .await
        .map_err(|error| InfraError::External(format!("SQLite 维护线程异常: {error}")))?
}

#[cfg(test)]
#[path = "sqlite_space_tests.rs"]
mod tests;
