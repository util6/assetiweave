#![allow(clippy::disallowed_methods)]
use crate::backend::{
    application::{AppError, AppResult},
    infrastructure::target_catalog::TargetCatalog,
};
use sqlx::SqlitePool;

pub async fn seed_defaults_sqlx(pool: &SqlitePool) -> AppResult<()> {
    let catalog = TargetCatalog::builtin_for_tests()?;
    super::defaults::seed_defaults_with_catalog(pool, &catalog).await
}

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
    seed_defaults_sqlx(pool).await?;
    // Production binaries ship no adapter scripts; tests stage a realistic
    // managed directory from the repository fixtures before discovery.
    let managed_root =
        home.join(crate::backend::infrastructure::app_settings::CONVERSATION_ADAPTER_DIR_NAME);
    crate::backend::infrastructure::conversations::test_fixtures::materialize_builtin_adapter_fixtures(
        &managed_root,
    )
    .map_err(AppError::external)?;
    let adapters =
        crate::backend::infrastructure::conversations::discover_managed_conversation_adapters_at(
            &managed_root,
        )?;
    crate::backend::application::conversations::adapter_bootstrap::seed_discovered_conversation_adapters(pool, &adapters).await?;
    if let Some(temp_home) = temp_home {
        let _ = std::fs::remove_dir_all(temp_home);
    }
    Ok(())
}
