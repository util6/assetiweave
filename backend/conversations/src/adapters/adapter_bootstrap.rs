use crate::model::{
    ConversationAdapter, ConversationAdapterKind, ConversationAdapterRuntimeGateStatus,
    ConversationAdapterTrustState,
};
use asset_core::contracts::{AppError, AppResult};
use plugin_manager::{normalize_plugin_id, EnabledPluginsStore};
use sqlx::{SqliteConnection, SqlitePool};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// One-time marker for the `plugin_enablements` bootstrap seed / migration.
///
/// It lives in its own `app_settings` row so an intentional empty declaration
/// (e.g. a user who disabled every plugin in `plugins.json` or via UI) is never
/// resurrected from `conversation_adapters` on the next start.
pub const PLUGIN_ENABLEMENTS_INIT_MARKER_SETTINGS_ID: &str =
    "conversation.plugin_enablements_initialized_v1";

/// Seed SQLite `plugin_enablements` exactly once.
///
/// Priority on first boot after the upgrade:
/// 1. If legacy `$ASSETIWEAVE_HOME/plugins.json` exists and parses cleanly, import
///    its declarations read-only (even if empty `[]`).
/// 2. Otherwise (missing or corrupt file), seed once from installed, valid, and
///    enabled `conversation_adapters`.
pub async fn initialize_plugin_enablements_once_on_startup(pool: &SqlitePool, home: &Path) {
    match initialize_plugin_enablements_once(pool, home).await {
        Ok(0) => {}
        Ok(seeded) => tracing::info!(
            target: "assetiweave.operation",
            operation = "app.plugin.enablement_seed",
            seeded,
            "plugin_enablements was initialized once on startup"
        ),
        Err(error) => tracing::warn!(
            target: "assetiweave.operation",
            operation = "app.plugin.enablement_seed",
            error = %error,
            "plugin_enablements could not be initialized; it will be retried on the next start"
        ),
    }
}

/// Returns the number of enabled plugin ids written; `0` means "already initialized"
/// or "empty declaration preserved".
pub async fn initialize_plugin_enablements_once(
    pool: &SqlitePool,
    home: &Path,
) -> AppResult<usize> {
    if plugin_enablements_marker_present(pool).await? {
        return Ok(0);
    }
    if asset_core::db::has_any_plugin_enablements_sqlx(pool).await? {
        let mut tx = asset_core::db::begin_immediate(pool).await?;
        write_plugin_enablements_marker_tx(&mut tx, 0).await?;
        tx.commit().await.map_err(AppError::Db)?;
        return Ok(0);
    }

    let plugin_by_adapter: BTreeMap<String, String> = store_adapter_package_bridge(pool).await?;
    let legacy_store = EnabledPluginsStore::new(home);
    let mut imported_from_legacy_file: Option<BTreeSet<String>> = None;
    if legacy_store.path().exists() {
        match legacy_store.load().await {
            Ok(declared) => {
                let ids = declared
                    .ids()
                    .iter()
                    .map(|raw| {
                        plugin_by_adapter
                            .get(raw)
                            .cloned()
                            .unwrap_or_else(|| normalize_plugin_id(raw).into_owned())
                    })
                    .collect::<BTreeSet<_>>();
                imported_from_legacy_file = Some(ids);
            }
            Err(error) => {
                tracing::warn!(
                    target: "assetiweave.operation",
                    operation = "app.plugin.enablement_legacy_import",
                    path = %legacy_store.path().display(),
                    error = %error,
                    "legacy plugins.json is unreadable or corrupt; falling back to installed adapter seed"
                );
            }
        }
    }

    let plugin_ids = match imported_from_legacy_file {
        Some(ids) => ids,
        None => collect_seed_candidate_plugin_ids(pool, &plugin_by_adapter).await?,
    };

    let seeded = plugin_ids.len();
    let mut tx = asset_core::db::begin_immediate(pool).await?;
    for plugin_id in &plugin_ids {
        asset_core::db::set_plugin_enabled_sqlx_tx(&mut tx, plugin_id, true).await?;
    }
    write_plugin_enablements_marker_tx(&mut tx, seeded).await?;
    if seeded > 0 {
        asset_core::db::bump_state_revision_sqlx(
            &mut tx,
            asset_core::contracts::StateDomain::Adapters,
        )
        .await?;
    }
    tx.commit().await.map_err(AppError::Db)?;
    Ok(seeded)
}

async fn collect_seed_candidate_plugin_ids(
    pool: &SqlitePool,
    plugin_by_adapter: &BTreeMap<String, String>,
) -> AppResult<BTreeSet<String>> {
    let mut ids = BTreeSet::new();
    for adapter in crate::adapters::adapters::list_conversation_adapters_sqlx(pool).await? {
        if !is_seed_candidate(&adapter) {
            continue;
        }
        let plugin_id = plugin_by_adapter
            .get(&adapter.id)
            .cloned()
            .unwrap_or_else(|| normalize_plugin_id(&adapter.id).into_owned());
        ids.insert(plugin_id);
    }
    Ok(ids)
}

fn is_seed_candidate(adapter: &ConversationAdapter) -> bool {
    if !adapter.enabled {
        return false;
    }
    if !matches!(
        adapter.trust_state,
        ConversationAdapterTrustState::Trusted | ConversationAdapterTrustState::BuiltIn
    ) {
        return false;
    }
    crate::adapters::conversation_plugin_enablement::adapter_manifest_unavailable_reason(adapter)
        .is_none()
}

async fn store_adapter_package_bridge(pool: &SqlitePool) -> AppResult<BTreeMap<String, String>> {
    Ok(
        crate::adapters::packages::list_conversation_adapter_packages_sqlx(pool)
            .await?
            .into_iter()
            .map(|package| {
                (
                    package.adapter_id,
                    normalize_plugin_id(&package.package_id).into_owned(),
                )
            })
            .collect(),
    )
}

async fn plugin_enablements_marker_present(pool: &SqlitePool) -> AppResult<bool> {
    let present: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM app_settings WHERE settings_id = ?1 LIMIT 1")
            .bind(PLUGIN_ENABLEMENTS_INIT_MARKER_SETTINGS_ID)
            .fetch_optional(pool)
            .await?;
    Ok(present.is_some())
}

async fn write_plugin_enablements_marker_tx(
    connection: &mut SqliteConnection,
    seeded: usize,
) -> AppResult<()> {
    let payload = serde_json::json!({
        "status": "done",
        "seeded_plugins": seeded,
        "completed_at": chrono::Utc::now().to_rfc3339(),
    });
    asset_core::db::upsert_setting_marker_sqlx_tx(
        connection,
        PLUGIN_ENABLEMENTS_INIT_MARKER_SETTINGS_ID,
        &payload.to_string(),
    )
    .await?;
    Ok(())
}

/// Migrate legacy `dev_override` package rows into immutable managed snapshots.
///
/// #199/#195：这段迁移会复制目录并计算内容 hash，属于启动期的重 I/O 对账，
/// 不能挂在租户切换这类即时请求路径上（ADR-0017）。它只在启动对账时执行一次，
/// 且失败只记录告警：遗留行会被就地标记为不可运行，用户修复后下次启动重试，
/// 不能因为一次迁移失败阻断整个启动。
pub async fn migrate_legacy_dev_override_packages_on_startup(pool: &SqlitePool) {
    log_dev_override_migration_result(
        crate::adapters::conversation_script_catalog::migrate_legacy_dev_override_packages(pool)
            .await,
    );
}

/// Variant accepting an explicit managed adapter root so callers never read `ASSETIWEAVE_HOME`.
pub async fn migrate_legacy_dev_override_packages_on_startup_at(
    pool: &SqlitePool,
    managed_root: &std::path::Path,
) {
    log_dev_override_migration_result(
        crate::adapters::conversation_script_catalog::migrate_legacy_dev_override_packages_at(
            pool,
            managed_root,
        )
        .await,
    );
}

fn log_dev_override_migration_result(result: AppResult<usize>) {
    match result {
        Ok(0) => {}
        Ok(migrated) => tracing::info!(
            target: "assetiweave.operation",
            operation = "app.environment.conversation_adapter_dev_override_migration",
            migrated,
            "legacy dev_override conversation adapter packages were migrated at startup"
        ),
        Err(error) => tracing::warn!(
            target: "assetiweave.operation",
            operation = "app.environment.conversation_adapter_dev_override_migration",
            error = %error,
            "legacy dev_override conversation adapter migration was skipped"
        ),
    }
}

/// Project the adapters discovered in the managed user directory into one tenant.
///
/// Application owns the orchestration; infrastructure normalizes file paths and
/// materializes adapter metadata while Store persists the observed rows. The
/// seed never grants trust: discovery records what is on disk, and only an
/// explicit promotion/install/registration writes a trusted hash.
pub async fn seed_discovered_conversation_adapters(
    pool: &SqlitePool,
    adapters: &[ConversationAdapter],
) -> AppResult<()> {
    let mut discovered_adapters = adapters.to_vec();
    for adapter in &mut discovered_adapters {
        crate::adapters::runner::path_normalization::normalize_conversation_adapter_paths(adapter)?;
    }

    crate::adapters::adapters::seed_discovered_conversation_adapters_sqlx(
        pool,
        discovered_adapters,
    )
    .await
    .map_err(AppError::external)?;
    normalize_conversation_paths(pool, "default").await?;
    reconcile_app_conversation_adapters(pool, "default").await?;
    // 对账过程可能投影出市场包适配器（例如从旧版本升级上来的库），其来源行
    // 可能从未播种过。再补一次：只插入缺失行，不触碰用户改动。补播种是尽力
    // 而为，失败不应阻断启动。
    if let Err(error) =
        crate::adapters::adapters::seed_builtin_conversation_streams_sqlx(pool).await
    {
        tracing::warn!(
            target: "assetiweave.operation",
            operation = "app.conversation_adapter.builtin_source_seed",
            error = %error,
            "builtin conversation source backfill was skipped"
        );
    }
    Ok(())
}

/// Collapse legacy host-absolute paths back into portable anchors for one
/// tenant: conversation adapters, adapter packages, package versions and
/// conversation sources. Idempotent; only changed rows are rewritten.
pub async fn normalize_conversation_paths(pool: &SqlitePool, _tenant_id: &str) -> AppResult<()> {
    for mut adapter in crate::adapters::adapters::list_conversation_adapters_sqlx(pool).await? {
        let prev_manifest = adapter.manifest_path.clone();
        let prev_exec = adapter.executable_path.clone();
        crate::adapters::runner::path_normalization::normalize_conversation_adapter_paths(
            &mut adapter,
        )?;
        if adapter.manifest_path != prev_manifest || adapter.executable_path != prev_exec {
            crate::adapters::adapters::upsert_conversation_adapter_sqlx(pool, &adapter).await?;
        }
    }

    crate::sync::conversation_streams::normalize_persisted_streams(pool).await?;

    for mut package in
        crate::adapters::packages::list_conversation_adapter_packages_sqlx(pool).await?
    {
        let prev_install = package.install_dir.clone();
        let prev_manifest = package.manifest_path.clone();
        let prev_adapter_manifest = package.adapter_manifest_path.clone();
        let prev_source_url = package.source_url.clone();
        let prev_catalog_url = package.catalog_url.clone();
        crate::adapters::runner::path_normalization::normalize_conversation_adapter_package_paths(
            &mut package,
        )?;
        if package.install_dir != prev_install
            || package.manifest_path != prev_manifest
            || package.adapter_manifest_path != prev_adapter_manifest
            || package.source_url != prev_source_url
            || package.catalog_url != prev_catalog_url
        {
            crate::adapters::packages::upsert_conversation_adapter_package_sqlx(pool, &package)
                .await?;
        }

        for mut version in
            crate::adapters::packages::list_conversation_adapter_package_versions_sqlx(
                pool,
                &package.package_id,
            )
            .await?
        {
            let prev_dir = version.install_dir.clone();
            crate::adapters::runner::path_normalization::normalize_conversation_adapter_version_paths(
                &mut version,
            )?;
            if version.install_dir != prev_dir {
                crate::adapters::packages::update_conversation_adapter_package_version_install_dir_sqlx(
                    pool,
                    &version.package_id,
                    &version.version,
                    &version.install_dir,
                )
                .await?;
            }
        }
    }
    Ok(())
}

pub async fn heal_legacy_brand_manifest_mismatch_packages(pool: &SqlitePool) -> AppResult<usize> {
    let packages = crate::adapters::packages::list_conversation_adapter_packages_sqlx(pool).await?;
    let mut healed = 0usize;
    for mut package in packages {
        if package.runtime_ready
            || package.runtime_gate_status != ConversationAdapterRuntimeGateStatus::ManifestInvalid
        {
            continue;
        }
        let Ok(install_dir) = asset_core::host::path_utils::expand_path(&package.install_dir)
        else {
            continue;
        };
        let Ok(validation) =
            crate::adapters::runner::validate_conversation_adapter_package_dir(&install_dir)
        else {
            continue;
        };
        if !crate::adapters::conversation_script_catalog::version_ops::package_manifest_id_matches(
            &validation.manifest.package_id,
            &package.package_id,
        ) {
            continue;
        }
        if validation.manifest.version != package.version
            || validation.adapter_validation.manifest.id != package.adapter_id
        {
            continue;
        }
        let Some(trusted_hash) = package
            .trusted_package_hash
            .as_deref()
            .or(package.installed_content_hash.as_deref())
        else {
            continue;
        };
        if validation.content_hash != trusted_hash {
            continue;
        }
        let now = chrono::Utc::now().to_rfc3339();
        package.runtime_ready = true;
        package.runtime_gate_status = ConversationAdapterRuntimeGateStatus::Ready;
        package.installed_content_hash = Some(validation.content_hash);
        package.error_message = None;
        package.runtime_validated_at = Some(now.clone());
        package.updated_at = now;
        crate::adapters::packages::upsert_conversation_adapter_package_sqlx(pool, &package).await?;
        healed += 1;
    }
    Ok(healed)
}

pub async fn reconcile_app_conversation_adapters(
    pool: &SqlitePool,
    tenant_id: &str,
) -> AppResult<()> {
    let settings =
        asset_core::runtime::settings_persistence::load_or_import_app_settings_sqlx(pool).await?;
    // Self-healing: prune obsolete standalone workbuddy adapter records only if present.
    let has_legacy_workbuddy: i64 = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM conversation_adapters WHERE id = 'workbuddy') \
         OR EXISTS(SELECT 1 FROM conversation_streams WHERE id = 'workbuddy-live' OR adapter_id = 'workbuddy') \
         OR EXISTS(SELECT 1 FROM conversation_sessions WHERE adapter_id = 'workbuddy')",
    )
    .fetch_one(pool)
    .await
    .unwrap_or(0);
    if has_legacy_workbuddy != 0 {
        let _ = sqlx::query("DELETE FROM conversation_adapters WHERE id = 'workbuddy'")
            .execute(pool)
            .await;
        let _ = sqlx::query(
            "DELETE FROM conversation_streams WHERE id = 'workbuddy-live' OR adapter_id = 'workbuddy'",
        )
        .execute(pool)
        .await;
        let _ = sqlx::query(
            "UPDATE conversation_sessions SET adapter_id = 'codebuddy' WHERE adapter_id = 'workbuddy'",
        )
        .execute(pool)
        .await;
    }
    if let Err(error) = heal_legacy_brand_manifest_mismatch_packages(pool).await {
        tracing::warn!(
            target: "assetiweave.operation",
            operation = "app.environment.conversation_adapter_brand_heal",
            tenant_id = %tenant_id,
            error = %error,
            "failed to heal legacy brand manifest mismatch packages"
        );
    }
    let packages = crate::adapters::packages::list_conversation_adapter_packages_sqlx(pool).await?;
    for package in packages {
        let mut adapter = if package.runtime_ready
            && package.runtime_gate_status == ConversationAdapterRuntimeGateStatus::Ready
        {
            async {
                let manifest_path =
                    asset_core::host::path_utils::expand_path(&package.adapter_manifest_path)?;
                let preview = crate::adapters::runner::register_external_adapter_with_settings(
                    crate::adapters::runner::ExternalAdapterRegisterParams {
                        manifest_path: manifest_path.to_string_lossy().to_string(),
                        dry_run: true,
                        yes: true,
                    },
                    &settings,
                )
                .await?;
                crate::adapters::runner::adapter_from_registration_preview(preview)
            }
            .await
            .map_err(|error| {
                tracing::warn!(
                    target: "assetiweave.operation",
                    operation = "app.environment.conversation_adapter_projection",
                    tenant_id = %tenant_id,
                    package_id = %package.package_id,
                    error = %error,
                    "conversation adapter package projection was disabled"
                );
                error
            })
            .ok()
        } else {
            None
        };
        if let Some(adapter) = adapter.as_mut() {
            crate::adapters::runner::path_normalization::normalize_conversation_adapter_paths(
                adapter,
            )?;
        }
        crate::adapters::adapters::set_app_conversation_adapter_projection_sqlx(
            pool,
            &package.adapter_id,
            adapter.as_ref(),
        )
        .await?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "adapter_bootstrap_tests.rs"]
mod tests;

pub async fn migrate_legacy_adapter_hashes(pool: &SqlitePool) -> AppResult<()> {
    for mut adapter in crate::sync::conversation_storage::list_adapters(pool).await? {
        if adapter.kind != ConversationAdapterKind::External {
            continue;
        }
        let Some(manifest_path) = adapter.manifest_path.clone() else {
            continue;
        };
        let Ok(validation) = crate::adapters::runner::validate_external_adapter(
            crate::adapters::runner::ExternalAdapterValidateParams { manifest_path },
        ) else {
            continue;
        };
        let Some(trusted_hash) = adapter.trusted_hash.as_deref() else {
            continue;
        };
        let content_hash = validation.content_hash.as_str();
        if trusted_hash == content_hash {
            if adapter.content_hash.as_deref() != Some(content_hash) {
                adapter.content_hash = Some(validation.content_hash);
                crate::sync::conversation_storage::save_adapter(pool, &adapter).await?;
            }
            continue;
        }
        if Some(trusted_hash) == validation.executable_hash.as_deref()
            || trusted_hash == validation.manifest_hash
        {
            adapter.content_hash = Some(validation.content_hash.clone());
            adapter.trusted_hash = Some(validation.content_hash);
            crate::sync::conversation_storage::save_adapter(pool, &adapter).await?;
        }
    }
    Ok(())
}
