//! Test-support helpers: SQLite migration template cache and shared test DB setup.
//!
//! Unit tests create hundreds of fresh databases. Running every historical
//! migration from scratch on each one dominates test suites, so test builds
//! snapshot the fully migrated + repaired + converged database into a single
//! self-contained SQLite file keyed by a fingerprint of all bundled migration
//! versions and checksums, then copy that snapshot for each fresh test database.
//!
//! This module is compiled only under `cfg(test)` or the non-default
//! `test-support` Cargo feature (enabled by dev-dependencies of this crate and
//! downstream crates' test builds). Production binaries compile it out entirely
//! and keep using the native migration path in
//! `database::open_migrated_pool_native`.

use super::database::{open_migrated_pool_native_with_hooks, MigrationHook, MIGRATOR};
use crate::backend::store::{StoreError, StoreResult};
use sqlx::SqlitePool;
#[cfg(test)]
use std::{
    collections::BTreeSet,
    sync::{Mutex, OnceLock},
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
#[cfg(test)]
use uuid::Uuid;

/// Directory name under the OS temp directory that holds cached templates.
pub(crate) const TEMPLATE_CACHE_DIR_NAME: &str = "assetiweave-test-sqlite-templates";

const FINGERPRINT_PREFIX: &[u8] = b"assetiweave-sqlite-template-v6\0";

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[cfg(test)]
pub(crate) fn migrations_fingerprint(migrations: &[(i64, &[u8])]) -> String {
    migrations_fingerprint_with_hooks(migrations, &[])
}

pub(crate) fn migrations_fingerprint_with_hooks(
    migrations: &[(i64, &[u8])],
    hook_keys: &[&str],
) -> String {
    use sha2::{Digest, Sha256};

    let mut hasher = Sha256::new();
    hasher.update(FINGERPRINT_PREFIX);
    hasher.update((migrations.len() as u64).to_le_bytes());
    for (version, checksum) in migrations {
        hasher.update(version.to_le_bytes());
        hasher.update((checksum.len() as u64).to_le_bytes());
        hasher.update(checksum);
        hasher.update([0]);
    }
    if !hook_keys.is_empty() {
        hasher.update(b"hooks\0");
        hasher.update((hook_keys.len() as u64).to_le_bytes());
        for key in hook_keys {
            hasher.update((key.len() as u64).to_le_bytes());
            hasher.update(key.as_bytes());
            hasher.update([0]);
        }
    }
    format!("{:x}", hasher.finalize())
}

#[cfg(test)]
pub(crate) fn current_migrations_fingerprint() -> String {
    current_migrations_fingerprint_for_hooks(&[])
}

pub(crate) fn current_migrations_fingerprint_for_hooks(hook_keys: &[&str]) -> String {
    let migrations: Vec<(i64, Vec<u8>)> = MIGRATOR
        .iter()
        .map(|migration| (migration.version, migration.checksum.to_vec()))
        .collect();
    let borrowed: Vec<(i64, &[u8])> = migrations
        .iter()
        .map(|(version, checksum)| (*version, checksum.as_slice()))
        .collect();
    migrations_fingerprint_with_hooks(&borrowed, hook_keys)
}

pub(crate) fn template_cache_dir() -> PathBuf {
    std::env::temp_dir().join(TEMPLATE_CACHE_DIR_NAME)
}

pub(crate) fn template_path(cache_dir: &Path, fingerprint: &str) -> PathBuf {
    cache_dir.join(format!("{fingerprint}.sqlite"))
}

pub(crate) fn sidecar_path(path: &Path, suffix: &str) -> PathBuf {
    let mut raw = path.as_os_str().to_os_string();
    raw.push(suffix);
    PathBuf::from(raw)
}

pub(crate) fn remove_sqlite_sidecars(path: &Path) {
    for suffix in ["-wal", "-shm", "-journal"] {
        let _ = fs::remove_file(sidecar_path(path, suffix));
    }
}

pub(crate) fn publish_template(temp_path: &Path, cache_path: &Path) -> StoreResult<PathBuf> {
    if template_file_is_usable(cache_path) {
        remove_temp_snapshot(temp_path);
        return Ok(cache_path.to_path_buf());
    }

    // Rename within the same cache directory is atomic. On Unix it replaces a
    // racing/corrupt target without a missing-file window; on Windows rename
    // fails when the destination appeared, in which case the winner is reused.
    match fs::rename(temp_path, cache_path) {
        Ok(()) => {
            remove_sqlite_sidecars(cache_path);
            Ok(cache_path.to_path_buf())
        }
        Err(_) if template_file_is_usable(cache_path) => {
            remove_temp_snapshot(temp_path);
            Ok(cache_path.to_path_buf())
        }
        Err(error) => {
            if cache_path.exists() && fs::remove_file(cache_path).is_ok() {
                match fs::rename(temp_path, cache_path) {
                    Ok(()) => {
                        remove_sqlite_sidecars(cache_path);
                        return Ok(cache_path.to_path_buf());
                    }
                    Err(retry_error) => {
                        remove_temp_snapshot(temp_path);
                        return Err(StoreError::external(format!(
                            "publish SQLite template {}: {retry_error}",
                            cache_path.display()
                        )));
                    }
                }
            }
            remove_temp_snapshot(temp_path);
            Err(StoreError::external(format!(
                "publish SQLite template {}: {error}",
                cache_path.display()
            )))
        }
    }
}

#[cfg(test)]
pub(crate) async fn ensure_template(cache_dir: &Path, fingerprint: &str) -> StoreResult<PathBuf> {
    ensure_template_with_hooks(cache_dir, fingerprint, &[]).await
}

pub(crate) async fn ensure_template_with_hooks(
    cache_dir: &Path,
    fingerprint: &str,
    hooks: &[&dyn MigrationHook],
) -> StoreResult<PathBuf> {
    fs::create_dir_all(cache_dir).map_err(|error| {
        StoreError::external(format!(
            "create SQLite template cache directory {}: {error}",
            cache_dir.display()
        ))
    })?;
    let cache_path = template_path(cache_dir, fingerprint);
    if template_file_is_usable(&cache_path) {
        return Ok(cache_path);
    }

    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp_path = cache_dir.join(format!(
        ".{fingerprint}.{}.{}.tmp-{}",
        std::process::id(),
        counter,
        uuid::Uuid::new_v4()
    ));
    let mut guard = TempSnapshotGuard::new(temp_path.clone());
    let result = async {
        let pool = open_migrated_pool_native_with_hooks(&temp_path, hooks).await?;
        pool.close().await;
        normalize_template_snapshot(&temp_path)?;
        publish_template(&temp_path, &cache_path)
    }
    .await;
    let path = result?;
    guard.disarm();
    Ok(path)
}

#[cfg(test)]
pub(crate) async fn try_open_template_pool(db_path: &Path) -> StoreResult<Option<SqlitePool>> {
    try_open_template_pool_with_hooks(db_path, &[]).await
}

pub(crate) async fn try_open_template_pool_with_hooks(
    db_path: &Path,
    hooks: &[&dyn MigrationHook],
) -> StoreResult<Option<SqlitePool>> {
    if !is_template_eligible(db_path)? {
        return Ok(None);
    }
    let mut hook_keys = Vec::with_capacity(hooks.len());
    for hook in hooks {
        let Some(key) = hook.template_cache_key() else {
            return Ok(None);
        };
        hook_keys.push(key);
    }
    let fingerprint = current_migrations_fingerprint_for_hooks(&hook_keys);
    let template = ensure_template_with_hooks(&template_cache_dir(), &fingerprint, hooks).await?;
    if let Err(error) = fs::copy(&template, db_path) {
        let _ = fs::remove_file(db_path);
        remove_sqlite_sidecars(db_path);
        return Err(StoreError::external(format!(
            "clone SQLite template {} to {}: {error}",
            template.display(),
            db_path.display()
        )));
    }
    let pool = super::database::connect_pool(db_path).await?;
    Ok(Some(pool))
}

fn is_template_eligible(db_path: &Path) -> StoreResult<bool> {
    if db_path.as_os_str().is_empty()
        || db_path == Path::new(":memory:")
        || db_path.to_string_lossy().starts_with("file:")
    {
        return Ok(false);
    }
    for suffix in ["-wal", "-shm", "-journal"] {
        if sidecar_path(db_path, suffix).exists() {
            return Ok(false);
        }
    }
    match fs::symlink_metadata(db_path) {
        Ok(metadata) => Ok(metadata.is_file() && metadata.len() == 0),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if let Some(parent) = db_path.parent() {
                if !parent.as_os_str().is_empty() && !parent.is_dir() {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        Err(error) => Err(StoreError::external(format!(
            "inspect database path {} for template eligibility: {error}",
            db_path.display()
        ))),
    }
}

fn template_file_is_usable(path: &Path) -> bool {
    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };
    if !metadata.is_file() || metadata.len() < 16 {
        return false;
    }
    let Ok(mut file) = fs::File::open(path) else {
        return false;
    };
    let mut header = [0u8; 16];
    use std::io::Read;
    file.read_exact(&mut header).is_ok() && &header == b"SQLite format 3\0"
}

fn normalize_template_snapshot(path: &Path) -> StoreResult<()> {
    let conn = rusqlite::Connection::open(path).map_err(|error| {
        StoreError::external(format!(
            "open raw SQLite template {} for normalization: {error}",
            path.display()
        ))
    })?;
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
        .map_err(|error| {
            StoreError::external(format!(
                "checkpoint SQLite template {}: {error}",
                path.display()
            ))
        })?;
    let journal_mode: String = conn
        .query_row("PRAGMA journal_mode = DELETE", [], |row| row.get(0))
        .map_err(|error| {
            StoreError::external(format!(
                "switch SQLite template {} to DELETE journal mode: {error}",
                path.display()
            ))
        })?;
    drop(conn);
    if !journal_mode.eq_ignore_ascii_case("delete") {
        return Err(StoreError::external(format!(
            "SQLite template {} refused DELETE journal mode (got {journal_mode})",
            path.display()
        )));
    }
    for suffix in ["-wal", "-shm", "-journal"] {
        let sidecar = sidecar_path(path, suffix);
        if sidecar.exists() {
            return Err(StoreError::external(format!(
                "SQLite template {} still has sidecar {} after normalization",
                path.display(),
                sidecar.display()
            )));
        }
    }
    if fs::metadata(path)
        .map(|metadata| metadata.len())
        .unwrap_or(0)
        == 0
    {
        return Err(StoreError::external(format!(
            "SQLite template {} is empty after migration",
            path.display()
        )));
    }
    Ok(())
}

fn remove_temp_snapshot(path: &Path) {
    let _ = fs::remove_file(path);
    remove_sqlite_sidecars(path);
}

struct TempSnapshotGuard {
    path: Option<PathBuf>,
}

impl TempSnapshotGuard {
    fn new(path: PathBuf) -> Self {
        Self { path: Some(path) }
    }

    fn disarm(&mut self) {
        self.path = None;
    }
}

impl Drop for TempSnapshotGuard {
    fn drop(&mut self) {
        if let Some(path) = self.path.take() {
            remove_temp_snapshot(&path);
        }
    }
}

#[cfg(test)]
static INITIALIZED_DB_PATHS: OnceLock<Mutex<BTreeSet<PathBuf>>> = OnceLock::new();

#[cfg(test)]
fn initialized_db_paths() -> &'static Mutex<BTreeSet<PathBuf>> {
    INITIALIZED_DB_PATHS.get_or_init(|| Mutex::new(BTreeSet::new()))
}

#[cfg(test)]
impl super::Database {
    pub async fn open_initialized_async(db_path: &Path) -> StoreResult<Self> {
        let pool = super::open_migrated_pool(db_path).await?;
        // 作用域内取锁即释放，避免 std MutexGuard 跨 await 持有（await_holding_lock）。
        let already_initialized = initialized_db_paths()
            .lock()
            .map_err(StoreError::external)?
            .contains(db_path);
        if !already_initialized {
            crate::backend::application::system::test_support::init_test_database_at(
                &pool, db_path,
            )
            .await
            .map_err(StoreError::external)?;
            initialized_db_paths()
                .lock()
                .map_err(StoreError::external)?
                .insert(db_path.to_path_buf());
        }
        Ok(Self::from_pool(pool))
    }
}

#[cfg(test)]
pub async fn create_test_pool() -> SqlitePool {
    let path = std::env::temp_dir().join(format!("assetiweave-test-{}.sqlite", Uuid::new_v4()));
    let pool = super::open_migrated_pool(&path)
        .await
        .expect("open test pool");
    pool
}

#[cfg(test)]
#[path = "test_support_tests.rs"]
mod tests;
