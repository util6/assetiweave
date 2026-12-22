#![allow(clippy::disallowed_methods)]
use crate::backend::application::AppResult;
use sqlx::SqlitePool;

pub async fn init_test_database_at(pool: &SqlitePool, db_path: &std::path::Path) -> AppResult<()> {
    let env_home = std::env::var_os("ASSETIWEAVE_HOME")
        .filter(|raw| !raw.to_string_lossy().trim().is_empty())
        .map(std::path::PathBuf::from);
    let temp_home = if env_home.is_none() {
        Some(std::env::temp_dir().join(format!("assetiweave-test-init-{}", uuid::Uuid::new_v4())))
    } else {
        None
    };
    let home = env_home.or_else(|| temp_home.clone()).unwrap_or_else(|| {
        crate::backend::infrastructure::runtime::RuntimeConfig::for_isolated_db(
            db_path.to_path_buf(),
        )
        .home_dir
    });
    crate::backend::infrastructure::path_utils::ensure_app_library_dirs_at(&home)?;
    crate::backend::application::system::settings_persistence::load_or_import_app_settings_with_home_sqlx(
        pool,
        Some(&home),
    )
    .await?;
    if let Some(temp_home) = temp_home {
        let _ = std::fs::remove_dir_all(temp_home);
    }
    Ok(())
}
