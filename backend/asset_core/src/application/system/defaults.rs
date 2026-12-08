//! Application use cases for preparing and persisting default tenant data.

use crate::backend::{
    application::system::default_data::{
        active_default_sources_for_tenant, default_app_shortcuts, default_navigation_model,
        default_profiles_from_catalog, default_sources_for_tenant,
    },
    application::AppResult,
    domain::TargetProfile,
    infrastructure::target_catalog::TargetCatalog,
    store::{
        self, count_rows_sqlx, ensure_default_app_shortcuts_sqlx, ensure_local_identity_sqlx,
        ensure_navigation_model_items_sqlx, load_profiles_sqlx, load_source_sqlx,
        load_sources_sqlx, seed_app_shortcuts_sqlx, seed_navigation_model_sqlx,
        upsert_profile_sqlx, upsert_source_sqlx, DEFAULT_TENANT_ID,
    },
};
use sqlx::SqlitePool;

/// Prepare the application-owned default data set and persist it before the
/// runtime publishes the loaded target catalog.
pub async fn seed_defaults_with_catalog(
    pool: &SqlitePool,
    catalog: &TargetCatalog,
) -> AppResult<()> {
    ensure_local_identity_sqlx(pool).await?;
    let tenant_id = DEFAULT_TENANT_ID;

    seed_tenant_defaults_with_catalog(pool, tenant_id, catalog).await?;
    normalize_all_tenant_paths_sqlx(pool).await?;

    Ok(())
}

pub async fn seed_tenant_defaults_with_catalog(
    pool: &SqlitePool,
    tenant_id: &str,
    catalog: &TargetCatalog,
) -> AppResult<()> {
    if count_rows_sqlx(pool, tenant_id, "sources").await? == 0 {
        for source in active_default_sources_for_tenant(tenant_id) {
            upsert_source_sqlx(pool, tenant_id, &source).await?;
        }
    }
    ensure_library_source_sqlx(pool, tenant_id).await?;
    ensure_system_skill_source_sqlx(pool, tenant_id).await?;
    normalize_existing_sources_sqlx(pool, tenant_id).await?;

    if count_rows_sqlx(pool, tenant_id, "profiles").await? == 0 {
        for profile in default_profiles_from_catalog(catalog) {
            let profile = normalize_profile_paths(profile)?;
            upsert_profile_sqlx(pool, tenant_id, &profile).await?;
        }
    } else {
        ensure_default_profiles_sqlx(pool, tenant_id, catalog).await?;
    }
    // #389：这里只做「路径形态归一 + 零写入幂等」，绝不依据历史默认路径
    // 覆盖既有目标 Profile。历史上默认目标路径的演进（如 opencode 从
    // `@config/opencode/skills` 迁到 `~/.config/opencode/skills`）一律通过
    // 一次性 SQL 迁移完成；常驻启动路径覆盖用户已保存的 `target_paths`
    // 会让「改成正确路径 → 下次启动被改回去」无限重演。
    normalize_existing_profiles_sqlx(pool, tenant_id).await?;

    let default_navigation_model = default_navigation_model();
    if count_rows_sqlx(pool, tenant_id, "navigation_state").await? == 0 {
        seed_navigation_model_sqlx(pool, tenant_id, &default_navigation_model).await?;
    } else {
        ensure_navigation_model_items_sqlx(pool, tenant_id, &default_navigation_model).await?;
    }

    if count_rows_sqlx(pool, tenant_id, "app_shortcut_items").await? == 0 {
        seed_app_shortcuts_sqlx(pool, tenant_id, &default_app_shortcuts()).await?;
    } else {
        ensure_default_app_shortcuts_sqlx(pool, tenant_id, &default_app_shortcuts()).await?;
    }

    Ok(())
}

async fn ensure_default_profiles_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    catalog: &TargetCatalog,
) -> AppResult<()> {
    let existing_profiles = load_profiles_sqlx(pool, tenant_id).await?;
    for profile in default_profiles_from_catalog(catalog) {
        if existing_profiles
            .iter()
            .any(|existing| existing.id == profile.id)
        {
            continue;
        }
        let profile = normalize_profile_paths(profile)?;
        upsert_profile_sqlx(pool, tenant_id, &profile).await?;
    }
    Ok(())
}

async fn ensure_library_source_sqlx(pool: &SqlitePool, tenant_id: &str) -> AppResult<()> {
    if load_source_sqlx(pool, tenant_id, "assetiweave-library-skills")
        .await?
        .is_some()
    {
        return Ok(());
    }
    if let Some(source) = default_sources_for_tenant(tenant_id)
        .into_iter()
        .find(|source| source.id == "assetiweave-library-skills")
    {
        upsert_source_sqlx(pool, tenant_id, &source).await?;
    }
    Ok(())
}

async fn ensure_system_skill_source_sqlx(pool: &SqlitePool, tenant_id: &str) -> AppResult<()> {
    let source =
        crate::backend::domain::system_skill_source("~/.assetiweave/skills/.system".to_string());
    Ok(upsert_source_sqlx(pool, tenant_id, &source).await?)
}

async fn normalize_existing_sources_sqlx(pool: &SqlitePool, tenant_id: &str) -> AppResult<()> {
    for source in load_sources_sqlx(pool, tenant_id).await? {
        upsert_source_sqlx(pool, tenant_id, &source).await?;
    }
    Ok(())
}

/// 归一化既有目标 Profile 的路径形态（绝对路径折叠为便携锚点）。
///
/// ADR-0020 对存量路径收敛的约束是「幂等且零写入」：与
/// `store::catalog::source_repo::upsert_source_sqlx` 的「只有行真的变化才
/// 写库 / 推进修订」保持一致，这里先比较归一化结果与库中当前值，实质相同
/// 就直接跳过。稳态（所有路径已是合法便携锚点）下不产生任何写入，也不会
/// 推进 `asset_sources` 修订号。
async fn normalize_existing_profiles_sqlx(pool: &SqlitePool, tenant_id: &str) -> AppResult<()> {
    for profile in load_profiles_sqlx(pool, tenant_id).await? {
        let normalized = normalize_profile_paths(profile.clone())?;
        if normalized.target_paths == profile.target_paths {
            continue;
        }
        upsert_profile_sqlx(pool, tenant_id, &normalized).await?;
    }
    Ok(())
}

async fn normalize_all_tenant_paths_sqlx(pool: &SqlitePool) -> AppResult<()> {
    let tenant_ids = store::load_all_tenant_ids_sqlx(pool).await?;
    for tenant_id in tenant_ids {
        if tenant_id == DEFAULT_TENANT_ID {
            continue;
        }
        normalize_existing_sources_sqlx(pool, &tenant_id).await?;
        normalize_existing_profiles_sqlx(pool, &tenant_id).await?;
        crate::backend::application::system::conversation_adapters::normalize_conversation_paths(
            pool, &tenant_id,
        )
        .await?;
    }
    Ok(())
}

fn normalize_profile_paths(mut profile: TargetProfile) -> AppResult<TargetProfile> {
    profile.target_paths = profile
        .target_paths
        .iter()
        .map(|path| crate::backend::infrastructure::path_utils::normalize_path_for_storage(path))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(profile)
}

#[cfg(test)]
#[path = "defaults_tests.rs"]
mod tests;
