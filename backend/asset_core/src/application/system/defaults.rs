//! Application use cases for preparing and persisting default tenant data.

use crate::backend::{
    application::system::default_data::{
        active_default_sources, default_app_shortcuts, default_navigation_model,
        default_profiles_from_catalog, default_sources,
    },
    application::AppResult,
    domain::TargetProfile,
    infrastructure::target_catalog::TargetCatalog,
    store::{
        count_rows_sqlx, ensure_default_app_shortcuts_sqlx, ensure_navigation_model_items_sqlx,
        load_profiles_sqlx, load_source_sqlx, load_sources_sqlx, seed_navigation_model_sqlx,
        upsert_profile_sqlx, upsert_source_sqlx,
    },
};
use sqlx::SqlitePool;

/// Prepare the application-owned default data set and persist it before the
/// runtime publishes the loaded target catalog.
pub async fn seed_defaults_with_catalog(
    pool: &SqlitePool,
    catalog: &TargetCatalog,
) -> AppResult<()> {
    if count_rows_sqlx(pool, "skill_sources").await? == 0 {
        for source in active_default_sources() {
            upsert_source_sqlx(pool, &source).await?;
        }
    }
    ensure_library_source_sqlx(pool).await?;
    ensure_system_skill_source_sqlx(pool).await?;
    normalize_existing_sources_sqlx(pool).await?;

    if count_rows_sqlx(pool, "skill_mount_targets").await? == 0 {
        for profile in default_profiles_from_catalog(catalog) {
            let profile = normalize_profile_paths(profile)?;
            upsert_profile_sqlx(pool, &profile).await?;
        }
    } else {
        ensure_default_profiles_sqlx(pool, catalog).await?;
    }
    // #389：这里只做「路径形态归一 + 零写入幂等」，绝不依据历史默认路径
    // 覆盖既有目标 Profile。历史上默认目标路径的演进（如 opencode 从
    // `@config/opencode/skills` 迁到 `~/.config/opencode/skills`）一律通过
    // 一次性 SQL 迁移完成；常驻启动路径覆盖用户已保存的 `target_paths`
    // 会让「改成正确路径 → 下次启动被改回去」无限重演。
    normalize_existing_profiles_sqlx(pool).await?;

    let default_navigation_model = default_navigation_model();
    if count_rows_sqlx(pool, "navigation_state").await? == 0 {
        seed_navigation_model_sqlx(pool, &default_navigation_model).await?;
    } else {
        ensure_navigation_model_items_sqlx(pool, &default_navigation_model).await?;
    }

    ensure_default_app_shortcuts_sqlx(pool, &default_app_shortcuts()).await?;

    Ok(())
}

async fn ensure_default_profiles_sqlx(pool: &SqlitePool, catalog: &TargetCatalog) -> AppResult<()> {
    let existing_profiles = load_profiles_sqlx(pool).await?;
    for profile in default_profiles_from_catalog(catalog) {
        if existing_profiles
            .iter()
            .any(|existing| existing.id == profile.id)
        {
            continue;
        }
        let profile = normalize_profile_paths(profile)?;
        upsert_profile_sqlx(pool, &profile).await?;
    }
    Ok(())
}

async fn ensure_library_source_sqlx(pool: &SqlitePool) -> AppResult<()> {
    let default_root = crate::backend::infrastructure::scanner::skill_paths::default_skill_backup_root()
        .and_then(|path| {
            crate::backend::infrastructure::path_utils::normalize_std_path_for_storage(&path)
        })
        .unwrap_or_else(|_| "~/.assetiweave/skills".to_string());
    if let Some(mut existing) = load_source_sqlx(pool, "assetiweave-library-skills").await? {
        if !crate::backend::application::catalog::catalog_ops::is_os_temp_dir_path(&default_root)
            && crate::backend::application::catalog::catalog_ops::is_os_temp_dir_path(
                &existing.root_path,
            )
        {
            existing.root_path = default_root;
            upsert_source_sqlx(pool, &existing).await?;
        }
        return Ok(());
    }
    if let Some(source) = default_sources()
        .into_iter()
        .find(|source| source.id == "assetiweave-library-skills")
    {
        upsert_source_sqlx(pool, &source).await?;
    }
    Ok(())
}

async fn ensure_system_skill_source_sqlx(pool: &SqlitePool) -> AppResult<()> {
    if load_source_sqlx(pool, crate::backend::domain::SYSTEM_SKILL_SOURCE_ID)
        .await?
        .is_some()
    {
        return Ok(());
    }
    let source =
        crate::backend::domain::system_skill_source("~/.assetiweave/skills/.system".to_string());
    Ok(upsert_source_sqlx(pool, &source).await?)
}

async fn normalize_existing_sources_sqlx(pool: &SqlitePool) -> AppResult<()> {
    for mut source in load_sources_sqlx(pool).await? {
        let before = source.clone();
        if matches!(
            source.source_origin,
            crate::backend::domain::SourceOrigin::GitRepo
                | crate::backend::domain::SourceOrigin::LocalFolder
        ) && (source.repo_root.is_none()
            || source.git_remote_url.is_none()
            || source.git_branch.is_none()
            || source.git_commit_sha.is_none())
        {
            let is_app_or_library = crate::backend::infrastructure::path_utils::expand_path(
                &source.root_path,
            )
            .is_ok_and(|path| {
                crate::backend::infrastructure::scanner::skill_paths::is_app_library_path(&path)
            });
            if !is_app_or_library {
                crate::backend::application::catalog::sources::populate_git_metadata_for_source(
                    &mut source,
                );
            }
        }
        if source == before {
            continue;
        }
        upsert_source_sqlx(pool, &source).await?;
    }
    Ok(())
}

/// 归一化既有目标 Profile 的路径形态（绝对路径折叠为便携锚点）。
///
/// ADR-0020 对存量路径收敛的约束是「幂等且零写入」：与
/// `store::catalog::source_repo::upsert_source_sqlx` 的「只有行真的变化才
/// 写库 / 推进修订」保持一致，这里先比较归一化结果与库中当前值，实质相同
/// 就直接跳过。稳态（所有路径已是合法便携锚点）下不产生任何写入，也不会
/// 推进 `skills` 修订号。
async fn normalize_existing_profiles_sqlx(pool: &SqlitePool) -> AppResult<()> {
    for profile in load_profiles_sqlx(pool).await? {
        let normalized = normalize_profile_paths(profile.clone())?;
        if normalized.target_paths == profile.target_paths
            && normalized.workspace_root == profile.workspace_root
            && normalized.manifest_path == profile.manifest_path
            && normalized.projection_path == profile.projection_path
        {
            continue;
        }
        upsert_profile_sqlx(pool, &normalized).await?;
    }
    Ok(())
}

fn normalize_profile_paths(mut profile: TargetProfile) -> AppResult<TargetProfile> {
    profile.target_paths = profile
        .target_paths
        .iter()
        .map(|path| crate::backend::infrastructure::path_utils::normalize_path_for_storage(path))
        .collect::<Result<Vec<_>, _>>()?;
    profile.workspace_root = profile
        .workspace_root
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(crate::backend::infrastructure::path_utils::normalize_path_for_storage)
        .transpose()?;
    profile.manifest_path = profile
        .manifest_path
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(crate::backend::infrastructure::path_utils::normalize_path_for_storage)
        .transpose()?;
    profile.projection_path = profile
        .projection_path
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(crate::backend::infrastructure::path_utils::normalize_path_for_storage)
        .transpose()?;
    Ok(profile)
}

#[cfg(test)]
#[path = "defaults_tests.rs"]
mod tests;
