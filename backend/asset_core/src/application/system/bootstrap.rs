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

    async fn bootstrap_runtime_with_config(
        db_path: PathBuf,
        role: RuntimeRole,
        managed_root: PathBuf,
        runtime_config: RuntimeConfig,
    ) -> AppResult<std::sync::Arc<AppRuntime>> {
        if let Some(parent) = db_path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(AppError::external)?;
        }
        crate::backend::infrastructure::runtime::storage_migration::migrate_legacy_storage_if_needed(&db_path)?;
        if let Some(target_home) = db_path.parent() {
            let _ = crate::backend::infrastructure::runtime::storage_migration::migrate_legacy_skills_library_if_needed(target_home);
        }
        purge_legacy_agent_market_cache_disk_files(&runtime_config.home_dir);
        let pool = store::open_migrated_pool(&db_path).await?;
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
        let _ = crate::backend::infrastructure::app_settings::load_or_import_app_settings_with_home_sqlx(
            &pool,
            Some(&runtime_config.home_dir),
        )
        .await?;
        let target_catalog_dir = db_path
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."))
            .join("target-providers");
        let target_catalog = TargetCatalog::load_with_overrides(&target_catalog_dir)?;
        crate::backend::application::system::defaults::seed_defaults_with_catalog(
            &pool,
            &target_catalog,
        )
        .await?;
        crate::backend::application::system::icons::seed_builtin_brand_icons_on_startup(&pool)
            .await?;
        // #195：遗留 `dev_override` 迁移会复制目录并计算 hash，只在启动对账执行，
        // 不再挂在租户切换的同步请求路径上（ADR-0017）。失败只 warn，不阻断启动。
        crate::backend::application::system::conversation_adapters::migrate_legacy_dev_override_packages_on_startup(&pool)
            .await;
        let managed_conversation_adapters = tokio::task::spawn_blocking(move || {
            crate::backend::infrastructure::conversations::discover_managed_conversation_adapters_at(
                &managed_root,
            )
        })
        .await
        .map_err(AppError::external)?
        .map_err(AppError::external)?;
        let tenant_ids = store::load_all_tenant_ids_sqlx(&pool).await?;
        for tenant_id in &tenant_ids {
            seed_discovered_conversation_adapters(&pool, tenant_id, &managed_conversation_adapters)
                .await?;
            crate::backend::application::system::icons::migrate_legacy_shortcut_icons_once(
                &pool, tenant_id,
            )
            .await?;
        }
        // SQLite `plugin_enablements` is the single declarative enablement authority.
        // Import legacy `plugins.json` once if present, otherwise seed once from
        // valid enabled adapters and mark completion so empty states stay empty.
        crate::backend::application::system::conversation_adapters::initialize_plugin_enablements_once_on_startup(
            &pool,
            &runtime_config.home_dir,
        )
        .await;
        // #254：历史台账 / 定价底座的一次性收敛（auto 补齐 + 重算、脏文本定价行合并）。
        // 由 `model_pricing_metadata` 标记短路，每个租户只真正执行一次；纯 SQLite 小表
        // 整理，不扫目录、不触网，故不属于 ADR-0017 关注的长耗时启动任务。失败只 warn，
        // 不阻断启动（下次启动会重试）。
        for tenant_id in &tenant_ids {
            if let Err(error) = crate::backend::application::conversations::
                conversation_pricing_calibration::ensure_pricing_ledger_calibrated_sqlx(
                    &pool, tenant_id,
                )
                .await
            {
                tracing::warn!(
                    tenant_id = %tenant_id,
                    %error,
                    "pricing ledger calibration skipped"
                );
            }
        }

        let runtime = AppRuntime::bootstrap_with_config(
            db_path.clone(),
            pool,
            target_catalog_dir,
            target_catalog,
            managed_conversation_adapters,
            std::sync::Arc::new(runtime_config),
        )
        .await?;
        runtime.refresh_app_settings().await;
        let tenant_id = runtime.context().tenant.id.clone();
        migrate_legacy_adapter_hashes(runtime.db().pool(), &tenant_id).await?;
        // #260：把存量网页对话来源幂等纳管为初始 `web` 账号槽位。收敛失败只告警，
        // 不阻断启动——下一次启动会重跑，历史网页记录在任何情况下都不会被动到。
        adopt_legacy_accounts(&runtime, &tenant_ids).await;
        if role == RuntimeRole::ResidentHost {
            runtime.start_resident_services().await;
            crate::backend::application::accounts::web_keepalive::spawn_web_keepalive_scheduler(
                &runtime,
            );
            // #410：本地网页桥接只在常驻桌面宿主绑定 127.0.0.1；短命 Cli 进程与
            // 启动自检绝不抢占端口。端口冲突只写诊断，不阻断启动。
            crate::backend::application::web_bridge::start_local_web_bridge(&runtime).await;
        }
        Ok(runtime)
    }
}

/// 逐租户执行存量网页来源纳管；单个租户失败不影响其余租户与启动流程。
///
/// ADR-0017 的流水线红线针对「请求路径上的 >1s 长任务」；这里是启动收敛，
/// 发生在运行态开始接受后台工作之前，与既有 `converge_portable_paths`、
/// `fold_legacy_subagent_pseudo_turns`、`migrate_legacy_adapter_hashes` 同层同性质。
/// 工作量上界是「每个租户的网页来源条数」，且全流程幂等、可在下次启动重跑。
async fn adopt_legacy_accounts(
    runtime: &std::sync::Arc<crate::backend::infrastructure::runtime::AppRuntime>,
    tenant_ids: &[String],
) {
    for tenant_id in tenant_ids {
        let base = AppService::from_runtime(runtime);
        let service = if base.tenant_id() == tenant_id {
            base
        } else {
            match base.for_tenant(tenant_id).await {
                Ok(service) => service,
                Err(error) => {
                    tracing::warn!(
                        action = "account.legacy_adoption.scope_failed",
                        tenant_id = %tenant_id,
                        error = %error,
                        "skipped legacy account adoption for a tenant"
                    );
                    continue;
                }
            }
        };
        if let Err(error) = service.adopt_legacy_web_sources().await {
            tracing::warn!(
                action = "account.legacy_adoption.failed",
                tenant_id = %tenant_id,
                error = %error,
                "legacy web source adoption failed; will retry on next startup"
            );
        }
    }
}

/// Seed one tenant from the immutable built-in environment prepared by
/// `AppRuntime`. This boundary performs no filesystem writes.
pub async fn seed_discovered_conversation_adapters(
    pool: &SqlitePool,
    tenant_id: &str,
    adapters: &[ConversationAdapter],
) -> AppResult<()> {
    crate::backend::application::system::conversation_adapters::seed_discovered_conversation_adapters(
        pool, tenant_id, adapters,
    )
    .await
}

pub async fn migrate_legacy_adapter_hashes(pool: &SqlitePool, tenant_id: &str) -> AppResult<()> {
    for mut adapter in
        crate::backend::application::conversations::conversation_storage::list_adapters(
            pool, tenant_id,
        )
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
                    pool, tenant_id, &adapter,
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
                pool, tenant_id, &adapter,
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

#[cfg(test)]
#[path = "bootstrap_tests.rs"]
mod tests;
