use crate::backend::store::{StoreError, StoreResult};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};
use uuid::Uuid;

static INITIALIZED_DB_PATHS: OnceLock<Mutex<BTreeSet<PathBuf>>> = OnceLock::new();

fn initialized_db_paths() -> &'static Mutex<BTreeSet<PathBuf>> {
    INITIALIZED_DB_PATHS.get_or_init(|| Mutex::new(BTreeSet::new()))
}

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

pub async fn create_test_pool() -> sqlx::SqlitePool {
    let path = std::env::temp_dir().join(format!("assetiweave-test-{}.sqlite", Uuid::new_v4()));
    let pool = crate::backend::store::open_migrated_pool(&path)
        .await
        .expect("open test pool");
    crate::backend::application::system::test_support::seed_defaults_sqlx(&pool)
        .await
        .expect("seed defaults");
    pool
}
