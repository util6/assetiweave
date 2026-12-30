use crate::db::StoreError;
use crate::db::StoreResult;
use sqlx::{
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
    SqlitePool,
};
use std::{path::Path, time::Duration};

/// 单库 WAL 文件上限 64 MiB，超限截断而非无限增长。
pub(super) const CONNECTION_JOURNAL_SIZE_LIMIT_BYTES: u64 = 64 * 1024 * 1024;
/// 常驻宿主每连接页缓存：约 8 MiB（负值表示 KiB）。
pub(super) const RESIDENT_CACHE_SIZE_KIB: i32 = -8_000;
/// 常驻宿主只读池页映射上限：64 MiB。
pub(super) const RESIDENT_READ_MMAP_SIZE_BYTES: u64 = 64 * 1024 * 1024;
/// 常驻宿主语句缓存条数。
pub(super) const RESIDENT_STATEMENT_CACHE_CAPACITY: usize = 128;
/// 常驻宿主只读池最大并发连接数。
const RESIDENT_READ_MAX_CONNECTIONS: u32 = 4;

/// 短命 CLI 每连接页缓存：约 2 MiB（负值表示 KiB）。
const CLI_CACHE_SIZE_KIB: i32 = -2_000;
/// 短命 CLI 语句缓存条数。
const CLI_STATEMENT_CACHE_CAPACITY: usize = 32;

const DEFAULT_WRITE_LOCK_ATTEMPTS: usize = 5;
const OPTIMIZE_PRAGMA: &str = "PRAGMA optimize=0x10002";

/// 数据库连接池预算角色，对齐 `RuntimeRole` 的生命周期与内存预算。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatabasePoolProfile {
    /// 桌面常驻宿主：4 只读连接（8 MiB cache + 64 MiB mmap）+ 1 串行写连接（8 MiB cache + 0 mmap）。
    ResidentHost,
    /// 短命 CLI：1 只读连接（2 MiB cache + 0 mmap + 32 stmt）+ 1 串行写连接。
    Cli,
}

#[derive(Clone)]
pub struct Database {
    read_pool: SqlitePool,
    write_pool: Option<SqlitePool>,
}

impl Database {
    /// 使用物理分离的只读多连接池与单连接串行写池构造句柄。
    pub fn from_pools(read_pool: SqlitePool, write_pool: SqlitePool) -> Self {
        Self {
            read_pool,
            write_pool: Some(write_pool),
        }
    }

    /// 构造仅允许只读访问的数据库句柄（写操作入口会显式返回错误）。
    pub fn from_readonly_pool(read_pool: SqlitePool) -> Self {
        Self {
            read_pool,
            write_pool: None,
        }
    }

    /// 测试与存量兼容入口：将单一连接池同时绑定到读写槽位。
    pub fn from_pool(pool: SqlitePool) -> Self {
        Self {
            read_pool: pool.clone(),
            write_pool: Some(pool),
        }
    }

    /// 返回只读连接池（生产双池模式下强制 `PRAGMA query_only = ON`）。
    pub fn read_pool(&self) -> &SqlitePool {
        &self.read_pool
    }

    /// 返回单连接串行写池；若以只读模式打开则显式报错。
    pub fn write_pool(&self) -> StoreResult<&SqlitePool> {
        self.write_pool
            .as_ref()
            .ok_or_else(|| StoreError::Validation("database opened in read-only mode".to_string()))
    }

    /// 兼容入口：优先返回写池，只读模式下回退到读池。
    pub fn pool(&self) -> &SqlitePool {
        self.write_pool.as_ref().unwrap_or(&self.read_pool)
    }

    /// 唯一推荐的写事务入口：走串行写池，强制 `BEGIN IMMEDIATE` 并内置跨进程锁退避重试。
    pub async fn begin_write(&self) -> StoreResult<sqlx::Transaction<'static, sqlx::Sqlite>> {
        begin_immediate_with_retry(self.write_pool()?, DEFAULT_WRITE_LOCK_ATTEMPTS).await
    }

    /// 兼容别名：委派至 `begin_write`。
    pub async fn begin_immediate(&self) -> StoreResult<sqlx::Transaction<'static, sqlx::Sqlite>> {
        self.begin_write().await
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn open_async(db_path: &Path) -> StoreResult<Self> {
        open_migrated_database(db_path, DatabasePoolProfile::ResidentHost).await
    }
}

fn contains_exact_busy_code(msg: &str) -> bool {
    const CODES: &[&str] = &["code: 5", "code: 261", "code: 517", "code: 773"];
    for needle in CODES {
        let mut rest = msg;
        while let Some(pos) = rest.find(needle) {
            let after = &rest[pos + needle.len()..];
            if !after.as_bytes().first().is_some_and(u8::is_ascii_digit) {
                return true;
            }
            rest = after;
        }
    }
    false
}

/// 判定消息文本是否表示可重试的 SQLite 锁竞争错误（精确匹配 busy 错误码 `5`/`261`/`517`/`773`）。
pub fn is_retryable_db_lock_message(msg: &str) -> bool {
    msg.contains("database is locked")
        || msg.contains("database table is locked")
        || msg.contains("SQLITE_BUSY")
        || msg.contains("Resource temporarily unavailable")
        || msg.contains("timed out")
        || contains_exact_busy_code(msg)
}

/// 判定 `sqlx::Error` 是否为可重试的 SQLite 锁竞争错误。
/// 若数据库层携带了明确错误码，则仅对 `5`/`261`/`517`/`773` 返回 `true`，
/// 避免将 `516`/`520`/`522`/`526`/`531`/`1299` 等非锁错误误判为可重试。
pub fn is_retryable_db_lock_error(err: &sqlx::Error) -> bool {
    if let sqlx::Error::Database(db_err) = err {
        if let Some(code) = db_err.code() {
            return matches!(code.as_ref(), "5" | "261" | "517" | "773");
        }
        return is_retryable_db_lock_message(db_err.message());
    }
    is_retryable_db_lock_message(&err.to_string())
}

/// 开启只读 MVCC 快照事务（`BEGIN DEFERRED`），确保多语句读取落在同一数据库快照。
#[allow(clippy::disallowed_methods)] // Canonical BEGIN DEFERRED primitive.
pub async fn begin_read_snapshot(
    pool: &SqlitePool,
) -> StoreResult<sqlx::Transaction<'static, sqlx::Sqlite>> {
    let conn = pool.acquire().await.map_err(StoreError::external)?;
    sqlx::Transaction::begin(conn, Some(sqlx::SqlSafeStr::into_sql_str("BEGIN DEFERRED")))
        .await
        .map_err(StoreError::external)
}

/// 在已借出的单条连接上开启只读 MVCC 快照事务（供 `ATTACH DATABASE` 等连接级操作复用）。
#[allow(clippy::disallowed_methods)] // Canonical BEGIN DEFERRED connection primitive.
pub async fn begin_read_snapshot_on_connection<'c>(
    conn: &'c mut sqlx::SqliteConnection,
) -> StoreResult<sqlx::Transaction<'c, sqlx::Sqlite>> {
    sqlx::Transaction::begin(conn, Some(sqlx::SqlSafeStr::into_sql_str("BEGIN DEFERRED")))
        .await
        .map_err(StoreError::external)
}

/// 在已借出的单条连接上开启立即写事务（`BEGIN IMMEDIATE`）。
#[allow(clippy::disallowed_methods)] // Canonical BEGIN IMMEDIATE connection primitive.
pub async fn begin_immediate_on_connection<'c>(
    conn: &'c mut sqlx::SqliteConnection,
) -> StoreResult<sqlx::Transaction<'c, sqlx::Sqlite>> {
    sqlx::Transaction::begin(
        conn,
        Some(sqlx::SqlSafeStr::into_sql_str("BEGIN IMMEDIATE")),
    )
    .await
    .map_err(StoreError::external)
}

#[allow(clippy::disallowed_methods)] // Canonical BEGIN IMMEDIATE retry primitive.
async fn begin_immediate_sqlx_with_retry(
    pool: &SqlitePool,
    max_attempts: usize,
) -> Result<sqlx::Transaction<'static, sqlx::Sqlite>, sqlx::Error> {
    let attempts_limit = max_attempts.max(1);
    let mut attempt = 0usize;
    loop {
        attempt += 1;
        let conn = match pool.acquire().await {
            Ok(conn) => conn,
            Err(err) if attempt < attempts_limit && is_retryable_db_lock_error(&err) => {
                let delay = Duration::from_millis(50 + (attempt as u64) * 80);
                tokio::time::sleep(delay).await;
                continue;
            }
            Err(err) => return Err(err),
        };
        match sqlx::Transaction::begin(
            conn,
            Some(sqlx::SqlSafeStr::into_sql_str("BEGIN IMMEDIATE")),
        )
        .await
        {
            Ok(tx) => return Ok(tx),
            Err(err) if attempt < attempts_limit && is_retryable_db_lock_error(&err) => {
                let delay = Duration::from_millis(50 + (attempt as u64) * 80);
                tokio::time::sleep(delay).await;
            }
            Err(err) => return Err(err),
        }
    }
}

/// 显式开启 SQLite 立即写事务（`BEGIN IMMEDIATE`），内置默认重试。
pub async fn begin_immediate(
    pool: &SqlitePool,
) -> StoreResult<sqlx::Transaction<'static, sqlx::Sqlite>> {
    begin_immediate_with_retry(pool, DEFAULT_WRITE_LOCK_ATTEMPTS).await
}

/// 带显式重试上限的 `BEGIN IMMEDIATE` 入口。
pub async fn begin_immediate_with_retry(
    pool: &SqlitePool,
    max_attempts: usize,
) -> StoreResult<sqlx::Transaction<'static, sqlx::Sqlite>> {
    begin_immediate_sqlx_with_retry(pool, max_attempts)
        .await
        .map_err(StoreError::external)
}

fn base_sqlite_options(db_path: &Path) -> SqliteConnectOptions {
    SqliteConnectOptions::new()
        .filename(db_path)
        .create_if_missing(true)
        .foreign_keys(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .busy_timeout(Duration::from_secs(10))
        .pragma(
            "journal_size_limit",
            CONNECTION_JOURNAL_SIZE_LIMIT_BYTES.to_string(),
        )
        .pragma("temp_store", "MEMORY")
}

/// 兼容 `open_migrated_pool` 的通用连接池选项，预算已与 `ResidentHost` 对齐。
pub(super) fn sqlite_pool_options(db_path: &Path) -> SqliteConnectOptions {
    base_sqlite_options(db_path)
        .pragma("cache_size", RESIDENT_CACHE_SIZE_KIB.to_string())
        .pragma("mmap_size", RESIDENT_READ_MMAP_SIZE_BYTES.to_string())
        .statement_cache_capacity(RESIDENT_STATEMENT_CACHE_CAPACITY)
        .optimize_on_close(true, None)
}

fn read_pool_options(db_path: &Path, profile: DatabasePoolProfile) -> (u32, SqliteConnectOptions) {
    match profile {
        DatabasePoolProfile::ResidentHost => (
            RESIDENT_READ_MAX_CONNECTIONS,
            base_sqlite_options(db_path)
                .create_if_missing(false)
                .pragma("query_only", "ON")
                .pragma("cache_size", RESIDENT_CACHE_SIZE_KIB.to_string())
                .pragma("mmap_size", RESIDENT_READ_MMAP_SIZE_BYTES.to_string())
                .statement_cache_capacity(RESIDENT_STATEMENT_CACHE_CAPACITY)
                .optimize_on_close(false, None),
        ),
        DatabasePoolProfile::Cli => (
            1,
            base_sqlite_options(db_path)
                .create_if_missing(false)
                .pragma("query_only", "ON")
                .pragma("cache_size", CLI_CACHE_SIZE_KIB.to_string())
                .pragma("mmap_size", "0")
                .statement_cache_capacity(CLI_STATEMENT_CACHE_CAPACITY)
                .optimize_on_close(false, None),
        ),
    }
}

fn write_pool_options(db_path: &Path, profile: DatabasePoolProfile) -> SqliteConnectOptions {
    match profile {
        DatabasePoolProfile::ResidentHost => base_sqlite_options(db_path)
            .pragma("cache_size", RESIDENT_CACHE_SIZE_KIB.to_string())
            .pragma("mmap_size", "0")
            .statement_cache_capacity(RESIDENT_STATEMENT_CACHE_CAPACITY)
            .optimize_on_close(true, None),
        DatabasePoolProfile::Cli => base_sqlite_options(db_path)
            .pragma("cache_size", CLI_CACHE_SIZE_KIB.to_string())
            .pragma("mmap_size", "0")
            .statement_cache_capacity(CLI_STATEMENT_CACHE_CAPACITY)
            .optimize_on_close(false, None),
    }
}

pub async fn connect_pool(db_path: &Path) -> StoreResult<SqlitePool> {
    SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(sqlite_pool_options(db_path))
        .await
        .map_err(StoreError::external)
}

pub(super) async fn connect_write_pool(
    db_path: &Path,
    profile: DatabasePoolProfile,
) -> StoreResult<SqlitePool> {
    SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(write_pool_options(db_path, profile))
        .await
        .map_err(StoreError::external)
}

pub async fn connect_read_pool(
    db_path: &Path,
    profile: DatabasePoolProfile,
) -> StoreResult<SqlitePool> {
    let (max_connections, options) = read_pool_options(db_path, profile);
    SqlitePoolOptions::new()
        .max_connections(max_connections)
        .connect_with(options)
        .await
        .map_err(StoreError::external)
}

pub(super) async fn run_optimizer_pragma(pool: &SqlitePool) -> StoreResult<()> {
    sqlx::query(OPTIMIZE_PRAGMA)
        .execute(pool)
        .await
        .map_err(StoreError::external)?;
    Ok(())
}

/// 空闲维护执行报告（被动 WAL checkpoint 与渐进空闲页收缩）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IdleMaintenanceReport {
    pub skipped_busy: bool,
    pub wal_busy: i64,
    pub wal_log_pages: i64,
    pub wal_checkpointed_pages: i64,
    pub incremental_vacuum_pages: i64,
}

/// 在单连接写池上温和执行 `PRAGMA wal_checkpoint(PASSIVE)` 与 `PRAGMA incremental_vacuum(500)`，
/// 绝不阻塞正在读取快照的只读连接。
pub async fn run_idle_maintenance_on_write_pool(
    write_pool: &SqlitePool,
) -> StoreResult<IdleMaintenanceReport> {
    let Some(mut conn) = write_pool.try_acquire() else {
        return Ok(IdleMaintenanceReport {
            skipped_busy: true,
            ..Default::default()
        });
    };
    let (wal_busy, wal_log_pages, wal_checkpointed_pages): (i64, i64, i64) =
        match sqlx::query_as("PRAGMA wal_checkpoint(PASSIVE)")
            .fetch_one(&mut *conn)
            .await
        {
            Ok(row) => row,
            Err(ref err) if is_retryable_db_lock_error(err) => {
                return Ok(IdleMaintenanceReport {
                    skipped_busy: true,
                    ..Default::default()
                });
            }
            Err(err) => return Err(StoreError::external(err)),
        };
    let auto_vacuum: i64 = sqlx::query_scalar("PRAGMA auto_vacuum")
        .fetch_one(&mut *conn)
        .await
        .map_err(StoreError::external)?;
    let mut skipped_busy = false;
    let incremental_vacuum_pages = if wal_busy == 0 && auto_vacuum == 2 {
        let before: i64 = sqlx::query_scalar("PRAGMA freelist_count")
            .fetch_one(&mut *conn)
            .await
            .map_err(StoreError::external)?;
        if before > 0 {
            match sqlx::query("PRAGMA incremental_vacuum(500)")
                .execute(&mut *conn)
                .await
            {
                Ok(_) => {
                    let after: i64 = sqlx::query_scalar("PRAGMA freelist_count")
                        .fetch_one(&mut *conn)
                        .await
                        .map_err(StoreError::external)?;
                    before.saturating_sub(after)
                }
                Err(ref err) if is_retryable_db_lock_error(err) => {
                    skipped_busy = true;
                    0
                }
                Err(err) => return Err(StoreError::external(err)),
            }
        } else {
            0
        }
    } else {
        0
    };
    Ok(IdleMaintenanceReport {
        skipped_busy,
        wal_busy,
        wal_log_pages,
        wal_checkpointed_pages,
        incremental_vacuum_pages,
    })
}

fn readonly_pool_options(
    db_path: &Path,
    profile: DatabasePoolProfile,
    read_only_mode: bool,
) -> (u32, SqliteConnectOptions) {
    // Deliberately omit `journal_mode` and `synchronous`: setting them on a read-only
    // connection can trigger SQLITE_READONLY or attempt a write lock. Never set `immutable=1`
    // in production so uncommitted WAL frames remain visible.
    let base = SqliteConnectOptions::new()
        .filename(db_path)
        .create_if_missing(false)
        .read_only(read_only_mode)
        .busy_timeout(Duration::from_secs(10))
        .pragma("query_only", "ON")
        .pragma("temp_store", "MEMORY")
        .optimize_on_close(false, None);
    match profile {
        DatabasePoolProfile::ResidentHost => (
            RESIDENT_READ_MAX_CONNECTIONS,
            base.pragma("cache_size", RESIDENT_CACHE_SIZE_KIB.to_string())
                .pragma("mmap_size", RESIDENT_READ_MMAP_SIZE_BYTES.to_string())
                .statement_cache_capacity(RESIDENT_STATEMENT_CACHE_CAPACITY),
        ),
        DatabasePoolProfile::Cli => (
            1,
            base.pragma("cache_size", CLI_CACHE_SIZE_KIB.to_string())
                .pragma("mmap_size", "0")
                .statement_cache_capacity(CLI_STATEMENT_CACHE_CAPACITY),
        ),
    }
}

async fn try_connect_readonly_pool(
    db_path: &Path,
    profile: DatabasePoolProfile,
    read_only_mode: bool,
) -> Result<SqlitePool, sqlx::Error> {
    let (max_connections, options) = readonly_pool_options(db_path, profile, read_only_mode);
    let pool = SqlitePoolOptions::new()
        .max_connections(max_connections)
        .connect_with(options)
        .await?;
    match sqlx::query_scalar::<_, i64>("SELECT 1 FROM sqlite_master LIMIT 1")
        .fetch_optional(&pool)
        .await
    {
        Ok(_) => Ok(pool),
        Err(err) => {
            pool.close().await;
            Err(err)
        }
    }
}

fn is_sqlite_cantopen_error(err: &sqlx::Error) -> bool {
    if let Some(db_err) = err.as_database_error() {
        if let Some(code) = db_err.code() {
            let raw = code.as_ref();
            if raw == "14" || raw == "SQLITE_CANTOPEN" {
                return true;
            }
            if let Ok(num) = raw.parse::<i64>() {
                if num & 0xFF == 14 {
                    return true;
                }
            }
        }
    }
    let msg = err.to_string();
    msg.contains("SQLITE_CANTOPEN") || msg.contains("unable to open database file")
}

/// 以纯只读模式打开已初始化的主数据库（不建库、不迁移、不播种、不修复）。
/// 首选 `mode=ro`；若遇到干净关闭 WAL 缺 sidecar 或恢复态 Error 14，则回退一次
/// `mode=rw` + `create_if_missing(false)` + `PRAGMA query_only = ON`（禁用 `immutable=1`）。
pub async fn open_readonly_database(
    db_path: &Path,
    profile: DatabasePoolProfile,
) -> StoreResult<Database> {
    if !db_path.exists() {
        return Err(StoreError::NotFound(format!(
            "database is not initialized at {}; run a writable command or launch AssetIWeave first",
            db_path.display()
        )));
    }
    let pool = match try_connect_readonly_pool(db_path, profile, true).await {
        Ok(pool) => pool,
        Err(primary_err) if is_sqlite_cantopen_error(&primary_err) => {
            tracing::debug!(
                path = %db_path.display(),
                error = %primary_err,
                "read-only SQLite open hit CANTOPEN; retrying once with mode=rw + PRAGMA query_only=ON"
            );
            try_connect_readonly_pool(db_path, profile, false)
                .await
                .map_err(|fallback_err| {
                    StoreError::external(format!(
                        "failed to open database read-only at {} (ro: {primary_err}; rw+query_only: {fallback_err})",
                        db_path.display()
                    ))
                })?
        }
        Err(primary_err) => {
            return Err(StoreError::external(format!(
                "failed to open database read-only at {}: {primary_err}",
                db_path.display()
            )));
        }
    };
    let has_app_settings = match super::database::table_exists(&pool, "app_settings").await {
        Ok(exists) => exists,
        Err(err) => {
            pool.close().await;
            return Err(err);
        }
    };
    if !has_app_settings {
        pool.close().await;
        return Err(StoreError::NotFound(format!(
            "database is not initialized at {}; run a writable command or launch AssetIWeave first",
            db_path.display()
        )));
    }
    Ok(Database::from_readonly_pool(pool))
}

/// 打开并迁移主数据库，返回按 `DatabasePoolProfile` 物理隔离的读写双池句柄。
pub async fn open_migrated_database(
    db_path: &Path,
    profile: DatabasePoolProfile,
) -> StoreResult<Database> {
    open_migrated_database_with_hooks(db_path, profile, &[]).await
}

/// 显式传入迁移钩子打开并迁移主数据库。
pub async fn open_migrated_database_with_hooks(
    db_path: &Path,
    profile: DatabasePoolProfile,
    hooks: &[&dyn super::database::MigrationHook],
) -> StoreResult<Database> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(template_pool) =
        super::test_support::try_open_template_pool_with_hooks(db_path, hooks).await?
    {
        template_pool.close().await;
        let write_pool = connect_write_pool(db_path, profile).await?;
        let read_pool = connect_read_pool(db_path, profile).await?;
        return Ok(Database::from_pools(read_pool, write_pool));
    }
    // Always run migration & repair checks on the single write connection so the
    // role-specific budget (especially Cli's 2 MiB cache / 0 mmap) applies end-to-end.
    let write_pool = connect_write_pool(db_path, profile).await?;
    super::database::run_migrations_and_repairs(db_path, &write_pool, hooks).await?;
    let read_pool = connect_read_pool(db_path, profile).await?;
    Ok(Database::from_pools(read_pool, write_pool))
}

#[cfg(test)]
#[path = "database_pool_tests.rs"]
mod tests;
