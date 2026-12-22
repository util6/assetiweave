//! Application projection of prepared, application-owned built-in adapters.

use crate::backend::{
    application::{AppError, AppResult, AppService},
    domain::{ConversationAdapter, ConversationAdapterKind},
    infrastructure::app_settings::CONVERSATION_ADAPTER_DIR_NAME,
    infrastructure::runtime::{AppRuntime, RuntimeConfig, RuntimeRole},
    infrastructure::{path_utils::ensure_app_library_dirs_at, target_catalog::TargetCatalog},
    store,
};
use sqlx::SqlitePool;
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
            crate::backend::infrastructure::runtime::config::RuntimeConfigDefaults::from_dirs()
                .ok();
        if crate::backend::infrastructure::runtime::config::is_host_production_db_path(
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
                crate::backend::application::system::settings_persistence::load_app_settings_readonly_sqlx(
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
            crate::backend::infrastructure::runtime::storage_migration::migrate_legacy_storage_if_needed(&db_path)?;
            if let Some(target_home) = db_path.parent() {
                let _ = crate::backend::infrastructure::runtime::storage_migration::migrate_legacy_skills_library_if_needed(target_home);
            }
            let _ = crate::backend::infrastructure::search::conversation::migrate_legacy_default_search_index_dir_if_needed(&db_path);
            purge_legacy_agent_market_cache_disk_files(&runtime_config.home_dir);
            let profile = match role {
                RuntimeRole::ResidentHost => store::DatabasePoolProfile::ResidentHost,
                RuntimeRole::Cli => store::DatabasePoolProfile::Cli,
            };
            let db = store::open_migrated_database_with_hooks(
                &db_path,
                profile,
                &[&store::conversations::ConversationsMigrationHook],
            )
            .instrument(tracing::info_span!("assetiweave.bootstrap.migrate"))
            .await?;
            let pool = db.write_pool()?.clone();
            ensure_app_library_dirs_at(&runtime_config.home_dir)?;
            // #338：存量 `io.github.util6.*` 插件 ID 的三面配对迁移。SQL 迁移已在
            // `open_migrated_pool` 内跑完（只改 id 与目录 url），这里补磁盘目录改名、
            // 本地路径列与 plugins.json 的归一化；失败会整体回滚，不阻断启动。
            crate::backend::application::system::legacy_plugin_ids::migrate_legacy_plugin_ids_on_startup(
                &pool,
                &runtime_config.home_dir,
                &managed_root.join(
                    crate::backend::application::system::legacy_plugin_ids::PACKAGES_DIR_NAME,
                ),
            )
            .await;
            let _ = crate::backend::application::system::settings_persistence::load_or_import_app_settings_with_home_sqlx(
                &pool,
                Some(&runtime_config.home_dir),
            )
            .await?;
            cleanup_legacy_web_capture_artifacts_once_on_startup(&pool, &runtime_config).await;
            let target_catalog_dir = db_path
                .parent()
                .unwrap_or_else(|| std::path::Path::new("."))
                .join("target-providers");
            let target_catalog = TargetCatalog::load_with_overrides(&target_catalog_dir)?;
            async {
                crate::backend::application::system::defaults::seed_defaults_with_catalog(
                    &pool,
                    &target_catalog,
                )
                .await?;
                crate::backend::application::system::icons::seed_builtin_brand_icons_on_startup(&pool)
                    .await?;
                Ok::<(), AppError>(())
            }
            .instrument(tracing::info_span!("assetiweave.bootstrap.seed"))
            .await?;
            // #195：遗留 `dev_override` 迁移会复制目录并计算 hash，只在启动对账执行，
            // 不再挂在租户切换的同步请求路径上（ADR-0017）。失败只 warn，不阻断启动。
            crate::backend::application::system::conversation_adapters::migrate_legacy_dev_override_packages_on_startup(&pool)
                .await;
            let managed_conversation_adapters = async {
                tokio::task::spawn_blocking(move || {
                    crate::backend::infrastructure::conversations::discover_managed_conversation_adapters_at(
                        &managed_root,
                    )
                })
                .await
                .map_err(AppError::external)?
                .map_err(AppError::external)
            }
            .instrument(tracing::info_span!("assetiweave.bootstrap.discover_adapters"))
            .await?;
            seed_discovered_conversation_adapters(&pool, &managed_conversation_adapters).await?;
            crate::backend::application::system::icons::migrate_legacy_shortcut_icons_once(&pool)
                .await?;
            // SQLite `plugin_enablements` is the single declarative enablement authority.
            // Import legacy `plugins.json` once if present, otherwise seed once from
            // valid enabled adapters and mark completion so empty states stay empty.
            crate::backend::application::system::conversation_adapters::initialize_plugin_enablements_once_on_startup(
                &pool,
                &runtime_config.home_dir,
            )
            .await;
            // #254：历史台账 / 定价底座的一次性收敛（auto 补齐 + 重算、脏文本定价行合并）。
            // 由 `model_pricing_metadata` 标记短路，只真正执行一次；纯 SQLite 小表
            // 整理，不扫目录、不触网，故不属于 ADR-0017 关注的长耗时启动任务。失败只 warn，
            // 不阻断启动（下次启动会重试）。
            if let Err(error) = crate::backend::application::conversations::
                conversation_pricing_calibration::ensure_pricing_ledger_calibrated_sqlx(&pool)
                .await
            {
                tracing::warn!(%error, "pricing ledger calibration skipped");
            }

            let initial_settings =
                crate::backend::application::system::settings_persistence::load_or_import_app_settings_sqlx(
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
                crate::backend::application::system::settings_persistence::load_or_import_app_settings_sqlx(
                    &pool,
                )
                .await
                .unwrap_or_else(|_| serde_json::json!({}));
            runtime.update_app_settings_value(refreshed_settings);
            migrate_legacy_adapter_hashes(runtime.db().pool()).await?;
            // #410：14 位迁移已清理空邮箱的瘫痪网页账号壳（保留关联历史会话与数据流），
            // 启动阶段不再对未绑定的 web 数据流自动补建 `cookie_jar` 空壳账号，避免复活已清理壳。
            if role == RuntimeRole::ResidentHost {
                runtime.start_resident_services().await;
                // #410：本地网页桥接只在常驻桌面宿主绑定 127.0.0.1；短命 Cli 进程与
                // 启动自检绝不抢占端口。端口冲突只写诊断，不阻断启动。
                crate::backend::application::web_bridge::start_local_web_bridge(&runtime).await;
            }
            Ok(runtime)
        }
        .instrument(bootstrap_span)
        .await
    }
}

/// Seed the immutable built-in environment prepared by `AppRuntime`.
/// This boundary performs no filesystem writes.
pub async fn seed_discovered_conversation_adapters(
    pool: &SqlitePool,
    adapters: &[ConversationAdapter],
) -> AppResult<()> {
    crate::backend::application::system::conversation_adapters::seed_discovered_conversation_adapters(
        pool, adapters,
    )
    .await
}

pub async fn migrate_legacy_adapter_hashes(pool: &SqlitePool) -> AppResult<()> {
    for mut adapter in
        crate::backend::application::conversations::conversation_storage::list_adapters(pool)
            .await?
    {
        if adapter.kind != ConversationAdapterKind::External {
            continue;
        }
        let Some(manifest_path) = adapter.manifest_path.clone() else {
            continue;
        };
        let Ok(validation) =
            crate::backend::infrastructure::conversations::validate_external_adapter(
                crate::backend::infrastructure::conversations::ExternalAdapterValidateParams {
                    manifest_path,
                },
            )
        else {
            continue;
        };
        let Some(trusted_hash) = adapter.trusted_hash.as_deref() else {
            continue;
        };
        let content_hash = validation.content_hash.as_str();
        if trusted_hash == content_hash {
            if adapter.content_hash.as_deref() != Some(content_hash) {
                adapter.content_hash = Some(validation.content_hash);
                crate::backend::application::conversations::conversation_storage::save_adapter(
                    pool, &adapter,
                )
                .await?;
            }
            continue;
        }
        if Some(trusted_hash) == validation.executable_hash.as_deref()
            || trusted_hash == validation.manifest_hash
        {
            adapter.content_hash = Some(validation.content_hash.clone());
            adapter.trusted_hash = Some(validation.content_hash);
            crate::backend::application::conversations::conversation_storage::save_adapter(
                pool, &adapter,
            )
            .await?;
        }
    }
    Ok(())
}

fn purge_legacy_agent_market_cache_disk_files(home_dir: &std::path::Path) {
    let target = home_dir.join("cache").join("agent-market");
    if target.exists() {
        let _ = std::fs::remove_dir_all(&target);
    }
}

const LEGACY_WEB_CAPTURE_CLEANUP_MARKER_ID: &str = "legacy_web_capture_cleanup_v1";

/// #413：启动期一次性安全清理旧网页采集管线遗留产物：
/// - 删除属于 `web` 域（含已被 #410 迁移清理掉主行的孤儿 Cookie 快照）的凭据文件；
/// - 删除隔离受控浏览器缓存目录（`web-profiles` / `web_profiles`）；
/// - 严格保护 `acp` 域凭据文件与 `web-sources` / `web_sources` 标准化会话快照不受任何触碰。
async fn cleanup_legacy_web_capture_artifacts_once_on_startup(
    pool: &SqlitePool,
    runtime_config: &RuntimeConfig,
) {
    match cleanup_legacy_web_capture_artifacts_once(pool, runtime_config).await {
        Ok((0, 0)) => {}
        Ok((removed_credentials, removed_profile_dirs)) => tracing::info!(
            target: "assetiweave.operation",
            operation = "app.legacy_web_capture.cleanup",
            removed_credentials,
            removed_profile_dirs,
            "cleaned up legacy web capture credentials and isolated profile directories"
        ),
        Err(error) => tracing::warn!(
            target: "assetiweave.operation",
            operation = "app.legacy_web_capture.cleanup",
            error = %error,
            "failed to clean up legacy web capture artifacts; will retry on next startup"
        ),
    }
}

pub(crate) async fn cleanup_legacy_web_capture_artifacts_once(
    pool: &SqlitePool,
    runtime_config: &RuntimeConfig,
) -> AppResult<(usize, usize)> {
    let already_done: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM app_settings WHERE settings_id = ?1 LIMIT 1")
            .bind(LEGACY_WEB_CAPTURE_CLEANUP_MARKER_ID)
            .fetch_optional(pool)
            .await?;
    if already_done.is_some() {
        return Ok((0, 0));
    }

    let rows: Vec<(String, String)> = sqlx::query_as("SELECT DISTINCT id, domain FROM accounts")
        .fetch_all(pool)
        .await?;
    let mut web_ids = std::collections::HashSet::new();
    let mut non_web_ids = std::collections::HashSet::new();
    for (id, domain) in rows {
        if domain == "web" {
            web_ids.insert(id);
        } else {
            non_web_ids.insert(id);
        }
    }

    let mut removed_credentials = 0usize;
    let credentials_root = &runtime_config.credentials_root;
    if credentials_root.is_dir() {
        if let Ok(entries) = std::fs::read_dir(credentials_root) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|ext| ext.to_str()) != Some("json") || !path.is_file()
                {
                    continue;
                }
                let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                if non_web_ids.contains(stem) {
                    continue;
                }
                let should_remove = if web_ids.contains(stem) {
                    true
                } else {
                    is_legacy_web_credential_snapshot(&path)
                };
                if should_remove && std::fs::remove_file(&path).is_ok() {
                    removed_credentials += 1;
                }
            }
        }
    }

    let mut removed_profile_dirs = 0usize;
    let state_root = runtime_config.isolated_state_root();
    for dir_name in ["web-profiles", "web_profiles"] {
        let dir = state_root.join(dir_name);
        if dir.is_dir() && std::fs::remove_dir_all(&dir).is_ok() {
            removed_profile_dirs += 1;
        }
    }

    let payload = serde_json::json!({
        "status": "done",
        "removed_credentials": removed_credentials,
        "removed_profile_dirs": removed_profile_dirs,
        "completed_at": chrono::Utc::now().to_rfc3339(),
    });
    store::upsert_setting_marker_sqlx(
        pool,
        LEGACY_WEB_CAPTURE_CLEANUP_MARKER_ID,
        &payload.to_string(),
    )
    .await?;
    Ok((removed_credentials, removed_profile_dirs))
}

fn is_legacy_web_credential_snapshot(path: &std::path::Path) -> bool {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return false;
    };
    let Ok(snapshot) =
        serde_json::from_str::<crate::backend::domain::AccountCredentialSnapshot>(&raw)
    else {
        return false;
    };
    matches!(
        snapshot.auth_type,
        crate::backend::domain::AccountAuthType::CookieJar
            | crate::backend::domain::AccountAuthType::BrowserProfile
            | crate::backend::domain::AccountAuthType::CompanionBridge
    ) || (snapshot.cookie_jar.is_some()
        && snapshot.oauth.is_none()
        && snapshot.api_key.is_none()
        && snapshot.env_overrides.is_empty())
}

#[cfg(test)]
#[path = "bootstrap_tests.rs"]
mod tests;
