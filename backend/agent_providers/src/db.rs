use std::{path::Path, time::Duration};

use sqlx::{
    migrate::Migrator,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
    SqlitePool,
};

use crate::error::ProviderServiceError;

static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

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
        .busy_timeout(Duration::from_secs(10));

    let pool = SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(options)
        .await?;

    MIGRATOR.run(&pool).await?;
    Ok(pool)
}

#[cfg(test)]
#[path = "db_tests.rs"]
mod tests;
