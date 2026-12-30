use std::{path::Path, time::Duration};

use sqlx::{
    migrate::Migrator,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
    SqlitePool,
};

use crate::error::ProviderServiceError;

static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

struct SupersededMigration {
    version: i64,
    legacy_checksum: &'static str,
    required_tables: &'static [&'static str],
}

/// Earlier commits (`f66a8e26`, `224de4e0`) wrote M003 and M005 before `2fb04f96`
/// narrowed M003's temp-table cleanup and updated M005's header comment. Existing
/// `control_plane.sqlite` files that already applied those initial revisions carry
/// the old SHA-384 checksums; realign only those exact legacy checksums when the
/// target tables exist so startup does not panic.
const SUPERSEDED_MIGRATIONS: &[SupersededMigration] = &[
    SupersededMigration {
        version: 20261203000001,
        legacy_checksum: "FCD83662DBAAE86EFEA0B71F8F8EE81BE46889834753469B2350DC59768BF75275396D756E762AD638348623B935B165",
        required_tables: &["provider_instances", "provider_status_cache"],
    },
    SupersededMigration {
        version: 20261207000001,
        legacy_checksum: "4444ECE0F8533B2C0ED7643240D0BE143DFAD41E7296A76B4EAF8ADAA9CCED97043708487D73BC30A9EBC5C7BBDA4F89",
        required_tables: &["provider_model_preferences"],
    },
];

async fn table_exists(pool: &SqlitePool, name: &str) -> Result<bool, ProviderServiceError> {
    let exists: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1")
            .bind(name)
            .fetch_optional(pool)
            .await?;
    Ok(exists.is_some())
}

async fn repair_superseded_control_plane_migrations(
    pool: &SqlitePool,
) -> Result<(), ProviderServiceError> {
    if !table_exists(pool, "_sqlx_migrations").await? {
        return Ok(());
    }

    for entry in SUPERSEDED_MIGRATIONS {
        let checksum: Option<String> = sqlx::query_scalar(
            "SELECT upper(hex(checksum)) FROM _sqlx_migrations WHERE version = ?1",
        )
        .bind(entry.version)
        .fetch_optional(pool)
        .await?;

        if checksum.as_deref() != Some(entry.legacy_checksum) {
            continue;
        }

        for table in entry.required_tables {
            if !table_exists(pool, table).await? {
                return Err(ProviderServiceError::Invalid {
                    message: format!(
                        "cannot repair control-plane migration {} checksum: required table '{table}' is missing",
                        entry.version
                    ),
                });
            }
        }

        let Some(current) = MIGRATOR
            .iter()
            .find(|migration| migration.version == entry.version)
        else {
            continue;
        };

        sqlx::query("UPDATE _sqlx_migrations SET checksum = ?1 WHERE version = ?2")
            .bind(current.checksum.to_vec())
            .bind(entry.version)
            .execute(pool)
            .await?;
    }

    Ok(())
}

/// Opens (and migrates) the independent control-plane SQLite database.
///
/// Red lines: WAL journaling, `foreign_keys = ON`, and a non-zero busy timeout
/// must be preserved. No cross-database foreign keys are created here.
pub async fn open_control_plane_pool(
    database_path: &Path,
) -> Result<SqlitePool, ProviderServiceError> {
    if let Some(parent) = database_path.parent() {
        if !parent.as_os_str().is_empty() {
            tokio::fs::create_dir_all(parent).await?;
        }
    }

    let options = SqliteConnectOptions::new()
        .filename(database_path)
        .create_if_missing(true)
        .foreign_keys(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .busy_timeout(Duration::from_secs(10))
        .pragma("cache_size", "-1000")
        .pragma("mmap_size", "0")
        .pragma("temp_store", "MEMORY")
        .statement_cache_capacity(32);

    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await?;

    repair_superseded_control_plane_migrations(&pool).await?;
    MIGRATOR.run(&pool).await?;
    verify_foreign_key_integrity(&pool).await?;
    Ok(pool)
}

// WAL write transaction primitive verified by db_tests.rs and tracked by check-no-raw-pool-begin.mjs.
#[allow(dead_code)]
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

#[allow(dead_code)]
fn is_retryable_lock_message(msg: &str) -> bool {
    msg.contains("database is locked")
        || msg.contains("database table is locked")
        || msg.contains("SQLITE_BUSY")
        || msg.contains("Resource temporarily unavailable")
        || msg.contains("timed out")
        || contains_exact_busy_code(msg)
}

#[allow(dead_code)]
fn is_retryable_lock_error(err: &sqlx::Error) -> bool {
    if let sqlx::Error::Database(db_err) = err {
        if let Some(code) = db_err.code() {
            return matches!(code.as_ref(), "5" | "261" | "517" | "773");
        }
        return is_retryable_lock_message(db_err.message());
    }
    is_retryable_lock_message(&err.to_string())
}

/// Starts a WAL write transaction using `BEGIN IMMEDIATE` with lock-retry backoff.
#[allow(dead_code)]
#[allow(clippy::disallowed_methods)] // Canonical BEGIN IMMEDIATE retry primitive for control-plane DB.
pub async fn begin_immediate(
    pool: &SqlitePool,
) -> Result<sqlx::Transaction<'static, sqlx::Sqlite>, sqlx::Error> {
    const MAX_ATTEMPTS: usize = 5;
    let mut attempt = 0usize;
    loop {
        attempt += 1;
        let conn = match pool.acquire().await {
            Ok(conn) => conn,
            Err(err) if attempt < MAX_ATTEMPTS && is_retryable_lock_error(&err) => {
                tokio::time::sleep(Duration::from_millis(50 + (attempt as u64) * 80)).await;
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
            Err(err) if attempt < MAX_ATTEMPTS && is_retryable_lock_error(&err) => {
                tokio::time::sleep(Duration::from_millis(50 + (attempt as u64) * 80)).await;
            }
            Err(err) => return Err(err),
        }
    }
}

/// Refuses to hand out a pool whose schema reports a dangling reference.
///
/// M006 rebuilds `provider_instances`, which three child tables reference with
/// `ON DELETE CASCADE`. The rebuild stashes and restores those rows rather than
/// disabling foreign keys (the pragma is a no-op inside a transaction), so integrity is
/// restored by construction — but "by construction" is exactly the kind of claim that
/// rots. This check makes a violation a startup failure instead of a silent orphan.
async fn verify_foreign_key_integrity(pool: &SqlitePool) -> Result<(), ProviderServiceError> {
    let violations: Vec<(String, Option<i64>, String, i64)> =
        sqlx::query_as("PRAGMA foreign_key_check")
            .fetch_all(pool)
            .await?;
    if let Some((table, rowid, parent, _fkid)) = violations.first() {
        let rowid_display =
            rowid.map_or_else(|| "<without-rowid>".to_string(), |id| id.to_string());
        return Err(ProviderServiceError::Invalid {
            message: format!(
                "control-plane foreign key check failed: {table} row {rowid_display} references a \
                 missing row in {parent} ({} violation(s) total)",
                violations.len()
            ),
        });
    }
    Ok(())
}

#[cfg(test)]
#[path = "db_tests.rs"]
mod tests;
