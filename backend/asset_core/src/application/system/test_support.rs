use crate::backend::{
    application::{AppError, AppResult},
    infrastructure::target_catalog::TargetCatalog,
    store,
};
use sqlx::SqlitePool;

pub async fn seed_defaults_sqlx(pool: &SqlitePool) -> AppResult<()> {
    let catalog = TargetCatalog::builtin()?;
    super::defaults::seed_defaults_with_catalog(pool, &catalog).await
}

pub async fn seed_tenant_defaults_sqlx(pool: &SqlitePool, tenant_id: &str) -> AppResult<()> {
    let catalog = TargetCatalog::builtin()?;
    super::defaults::seed_tenant_defaults_with_catalog(pool, tenant_id, &catalog).await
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
    crate::backend::infrastructure::app_settings::load_or_import_app_settings_with_home_sqlx(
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
    super::conversation_adapters::seed_discovered_conversation_adapters(
        pool,
        store::DEFAULT_TENANT_ID,
        &adapters,
    )
    .await?;
    if let Some(temp_home) = temp_home {
        let _ = std::fs::remove_dir_all(temp_home);
    }
    Ok(())
}
