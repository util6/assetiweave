//! Application projection of prepared, application-owned built-in adapters.

use asset_core::{
    application::{AppError, AppResult},
    infrastructure::app_settings::CONVERSATION_ADAPTER_DIR_NAME,
    infrastructure::runtime::RuntimeConfig,
    infrastructure::{path_utils::ensure_app_library_dirs_at, target_catalog::TargetCatalog},
    store,
};
use crate::{AppHost as AppRuntime, AppService, RuntimeRole};
use std::path::PathBuf;

/// Initialize the infrastructure runtime under Application-owned startup
/// sequencing. Data migration runs before a resident runtime begins accepting
/// background work, and the published adapter catalog is refreshed afterward.
impl AppService {
    pub async fn bootstrap_runtime(
        db_path: PathBuf,
        role: RuntimeRole,
    ) -> AppResult<std::sync::Arc<AppRuntime>> {
        let config = RuntimeConfig::from_environment_or_isolated(&db_path)?;
        let managed_root = config.home_dir.join(CONVERSATION_ADAPTER_DIR_NAME);
        Self::bootstrap_runtime_with_config(db_path, role, managed_root, config).await
    }

    /// 仅基于显式传入的隔离数据库路径引导运行时，不读取进程环境变量。
    #[cfg(test)]
    pub(crate) async fn bootstrap_runtime_isolated(
        db_path: PathBuf,
        role: RuntimeRole,
    ) -> AppResult<std::sync::Arc<AppRuntime>> {
        let defaults =
            asset_core::infrastructure::runtime::config::RuntimeConfigDefaults::from_dirs()
                .ok();
        if asset_core::infrastructure::runtime::config::is_host_production_db_path(
            &db_path,
            defaults.as_ref(),
        ) {
            return Err(AppError::Validation(format!(
                "refusing to bootstrap host production database path {} in test process",
                db_path.display()
            )));
        }
        let config = RuntimeConfig::for_isolated_db(db_path.clone());
        let managed_root = config.conversation_adapter_dir();
        Self::bootstrap_runtime_with_config(db_path, role, managed_root, config).await
    }

    /// Bootstrap against an explicit managed adapter directory.
    ///
    /// Production always resolves the directory from `ASSETIWEAVE_HOME`;
    /// the parameter exists so callers can drive startup against a scoped
    /// directory without mutating process-wide environment state.
    #[cfg(test)]
    pub(crate) async fn bootstrap_runtime_with_managed_root(
        db_path: PathBuf,
        role: RuntimeRole,
        managed_root: PathBuf,
    ) -> AppResult<std::sync::Arc<AppRuntime>> {
        let runtime_config = RuntimeConfig::from_environment_or_isolated(&db_path)?;
        Self::bootstrap_runtime_with_config(db_path, role, managed_root, runtime_config).await
    }

    /// Pure read-only runtime bootstrap for short-lived read-only CLI commands.
    /// Creates zero directories/files, runs zero migrations, seeds, repairs, or disk walks.
    pub async fn bootstrap_readonly_runtime(
        db_path: PathBuf,
        role: RuntimeRole,
    ) -> AppResult<std::sync::Arc<AppRuntime>> {
        let runtime_config = RuntimeConfig::from_environment()?;
        Self::bootstrap_readonly_runtime_with_config(db_path, role, runtime_config).await
    }

    #[cfg(test)]
    pub(crate) async fn bootstrap_readonly_runtime_isolated(
        db_path: PathBuf,
        role: RuntimeRole,
    ) -> AppResult<std::sync::Arc<AppRuntime>> {
        let runtime_config = RuntimeConfig::for_isolated_db(db_path.clone());
        Self::bootstrap_readonly_runtime_with_config(db_path, role, runtime_config).await
    }

    async fn bootstrap_readonly_runtime_with_config(
        db_path: PathBuf,
        role: RuntimeRole,
        runtime_config: RuntimeConfig,
    ) -> AppResult<std::sync::Arc<AppRuntime>> {
        use tracing::Instrument;
        let span = tracing::info_span!(
            "assetiweave.bootstrap",
            mode = "readonly",
            role = ?role
        );
        async move {
            let profile = match role {
                RuntimeRole::ResidentHost => store::DatabasePoolProfile::ResidentHost,
                RuntimeRole::Cli => store::DatabasePoolProfile::Cli,
            };
            let db = store::open_readonly_database(&db_path, profile).await?;
            let target_catalog_dir = db_path
                .parent()
                .unwrap_or_else(|| std::path::Path::new("."))
                .join("target-providers");
            let target_catalog = TargetCatalog::load_with_overrides_readonly(&target_catalog_dir)?;
            let initial_settings =
                asset_core::application::system::settings_persistence::load_app_settings_readonly_sqlx(
                    db.read_pool(),
                )
                .await
                .unwrap_or_else(|_| serde_json::json!({}));
            AppRuntime::bootstrap_readonly_with_database(
                db_path,
                db,
                target_catalog_dir,
                target_catalog,
                std::sync::Arc::new(runtime_config),
                initial_settings,
            )
            .await
            .map_err(AppError::from)
        }
        .instrument(span)
        .await
    }

    async fn bootstrap_runtime_with_config(
        db_path: PathBuf,
        role: RuntimeRole,
        managed_root: PathBuf,
        runtime_config: RuntimeConfig,
    ) -> AppResult<std::sync::Arc<AppRuntime>> {
        use tracing::Instrument;
        let bootstrap_span = tracing::info_span!(
            "assetiweave.bootstrap",
            mode = "writable",
            role = ?role
        );
        async move {
            if let Some(parent) = db_path.parent().filter(|p| !p.as_os_str().is_empty()) {
                std::fs::create_dir_all(parent).map_err(AppError::external)?;
            }
            asset_core::infrastructure::runtime::storage_migration::migrate_legacy_storage_if_needed(&db_path)?;
            if let Some(target_home) = db_path.parent() {
                let _ = asset_core::infrastructure::runtime::storage_migration::migrate_legacy_skills_library_if_needed(target_home);
            }
            let _ = asset_core::infrastructure::search::conversation::migrate_legacy_default_search_index_dir_if_needed(&db_path);
            purge_legacy_agent_market_cache_disk_files(&runtime_config.home_dir);
            let profile = match role {
                RuntimeRole::ResidentHost => store::DatabasePoolProfile::ResidentHost,
                RuntimeRole::Cli => store::DatabasePoolProfile::Cli,
            };
            let migration_hook =
                store::conversations::ConversationsMigrationHook::with_source_id_rebind(
                    std::sync::Arc::new(crate::accounts::WebSyncSourceRebindHook),
                );
            let db = store::open_migrated_database_with_hooks(&db_path, profile, &[&migration_hook])
                .instrument(tracing::info_span!("assetiweave.bootstrap.migrate"))
                .await?;
            let pool = db.write_pool()?.clone();
            ensure_app_library_dirs_at(&runtime_config.home_dir)?;
            // #338：存量 `io.github.util6.*` 插件 ID 的三面配对迁移。SQL 迁移已在
            // `open_migrated_pool` 内跑完（只改 id 与目录 url），这里补磁盘目录改名、
            // 本地路径列与 plugins.json 的归一化；失败会整体回滚，不阻断启动。
            asset_core::application::conversations::legacy_plugin_ids::migrate_legacy_plugin_ids_on_startup(
                &pool,
                &runtime_config.home_dir,
                &managed_root.join(
                    asset_core::application::conversations::legacy_plugin_ids::PACKAGES_DIR_NAME,
                ),
            )
            .await;
            let _ = asset_core::application::system::settings_persistence::load_or_import_app_settings_with_home_sqlx(
                &pool,
                Some(&runtime_config.home_dir),
            )
            .await?;
            crate::accounts::legacy_cleanup::cleanup_legacy_web_capture_artifacts_once_on_startup(&pool, &runtime_config).await;
            let target_catalog_dir = db_path
                .parent()
                .unwrap_or_else(|| std::path::Path::new("."))
                .join("target-providers");
            let target_catalog = TargetCatalog::load_with_overrides(&target_catalog_dir)?;
            async {
                asset_core::application::system::defaults::seed_defaults_with_catalog(
                    &pool,
                    &target_catalog,
                )
                .await?;
                let default_navigation_model =
                    asset_core::application::system::default_data::default_navigation_model();
                if asset_core::store::count_rows_sqlx(&pool, "navigation_state").await? == 0 {
                    super::workbench::menu_repo::seed_navigation_model_sqlx(
                        &pool,
                        &default_navigation_model,
                    )
                    .await?;
                } else {
                    super::workbench::menu_repo::ensure_navigation_model_items_sqlx(
                        &pool,
                        &default_navigation_model,
                    )
                    .await?;
                }
                crate::brand_icons::seed_builtin_brand_icons_on_startup(&pool)
                    .await?;
                Ok::<(), AppError>(())
            }
            .instrument(tracing::info_span!("assetiweave.bootstrap.seed"))
            .await?;
            // #195：遗留 `dev_override` 迁移会复制目录并计算 hash，只在启动对账执行，
            // 不再挂在租户切换的同步请求路径上（ADR-0017）。失败只 warn，不阻断启动。
            asset_core::application::conversations::adapter_bootstrap::migrate_legacy_dev_override_packages_on_startup(&pool)
                .await;
            let managed_conversation_adapters = async {
                tokio::task::spawn_blocking(move || {
                    asset_core::infrastructure::conversations::discover_managed_conversation_adapters_at(
                        &managed_root,
                    )
                })
                .await
                .map_err(AppError::external)?
                .map_err(AppError::external)
            }
            .instrument(tracing::info_span!("assetiweave.bootstrap.discover_adapters"))
            .await?;
            asset_core::application::conversations::adapter_bootstrap::seed_discovered_conversation_adapters(&pool, &managed_conversation_adapters).await?;
            let legacy_shortcut_rows = store::load_app_shortcut_settings_sqlx(&pool)
                .await?
                .into_iter()
                .map(|shortcut| {
                    crate::brand_icons::LegacyShortcutIconRow {
                        profile_id: shortcut.profile_id,
                        display_icon: shortcut.display_icon,
                        accent_color: shortcut.accent_color,
                        icon_svg: shortcut.icon_svg,
                    }
                })
                .collect::<Vec<_>>();
            crate::brand_icons::migrate_legacy_shortcut_icons_once(
                &pool,
                &legacy_shortcut_rows,
            )
            .await?;
            // SQLite `plugin_enablements` is the single declarative enablement authority.
            // Import legacy `plugins.json` once if present, otherwise seed once from
            // valid enabled adapters and mark completion so empty states stay empty.
            asset_core::application::conversations::adapter_bootstrap::initialize_plugin_enablements_once_on_startup(
                &pool,
                &runtime_config.home_dir,
            )
            .await;
            // #254：历史台账 / 定价底座的一次性收敛（auto 补齐 + 重算、脏文本定价行合并）。
            // 由 `model_pricing_metadata` 标记短路，只真正执行一次；纯 SQLite 小表
            // 整理，不扫目录、不触网，故不属于 ADR-0017 关注的长耗时启动任务。失败只 warn，
            // 不阻断启动（下次启动会重试）。
            if let Err(error) = asset_core::application::conversations::
                conversation_pricing_calibration::ensure_pricing_ledger_calibrated_sqlx(&pool)
                .await
            {
                tracing::warn!(%error, "pricing ledger calibration skipped");
            }

            let initial_settings =
                asset_core::application::system::settings_persistence::load_or_import_app_settings_sqlx(
                    &pool,
                )
                .await
                .unwrap_or_else(|_| serde_json::json!({}));
            let runtime = AppRuntime::bootstrap_with_database(
                db_path.clone(),
                db,
                target_catalog_dir,
                target_catalog,
                managed_conversation_adapters,
                std::sync::Arc::new(runtime_config),
                initial_settings,
            )
            .await?;
            let refreshed_settings =
                asset_core::application::system::settings_persistence::load_or_import_app_settings_sqlx(
                    &pool,
                )
                .await
                .unwrap_or_else(|_| serde_json::json!({}));
            runtime.update_app_settings_value(refreshed_settings);
            asset_core::application::conversations::adapter_bootstrap::migrate_legacy_adapter_hashes(runtime.db().pool()).await?;
            // #410：14 位迁移已清理空邮箱的瘫痪网页账号壳（保留关联历史会话与数据流），
            // 启动阶段不再对未绑定的 web 数据流自动补建 `cookie_jar` 空壳账号，避免复活已清理壳。
            if role == RuntimeRole::ResidentHost {
                runtime.start_resident_services().await;
                // #410：本地网页桥接只在常驻桌面宿主绑定 127.0.0.1；短命 Cli 进程与
                // 启动自检绝不抢占端口。端口冲突只写诊断，不阻断启动。
                AppService::from_runtime(&runtime)
                    .start_local_web_bridge()
                    .await;
            }
            Ok(runtime)
        }
        .instrument(bootstrap_span)
        .await
    }
}

fn purge_legacy_agent_market_cache_disk_files(home_dir: &std::path::Path) {
    let target = home_dir.join("cache").join("agent-market");
    if target.exists() {
        let _ = std::fs::remove_dir_all(&target);
    }
}

#[cfg(test)]
#[path = "bootstrap_tests.rs"]
mod tests;
