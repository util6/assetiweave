use chrono::Utc;
use sqlx::SqlitePool;

use crate::backend::application::AppResult;
use crate::backend::domain::{Asset, AssetKind, GitSyncStatus, Source, SourceOrigin};
use crate::backend::infrastructure::path_utils::expand_path;
use std::collections::{HashMap, HashSet};

pub fn scan_source(source: &Source) -> AppResult<Vec<Asset>> {
    Ok(crate::backend::infrastructure::scanner::scan_source(
        source,
    )?)
}

pub fn scan_skill_source(source: &Source) -> AppResult<Vec<Asset>> {
    Ok(crate::backend::infrastructure::scanner::scan_skill_source(
        source,
    )?)
}

pub async fn scan_selected_sources(
    pool: &SqlitePool,
    sources: Vec<Source>,
    scan: fn(&Source) -> AppResult<Vec<Asset>>,
) -> AppResult<Vec<Asset>> {
    scan_selected_sources_with_progress(pool, sources, scan, |_, _, _| Ok(())).await
}

pub async fn scan_selected_sources_with_progress<F>(
    pool: &SqlitePool,
    sources: Vec<Source>,
    scan: fn(&Source) -> AppResult<Vec<Asset>>,
    mut before_source: F,
) -> AppResult<Vec<Asset>>
where
    F: FnMut(usize, usize, &Source) -> AppResult<()>,
{
    let sources = prune_missing_sources(pool, sources).await?;
    let total = sources.len();
    for (index, mut source) in sources.into_iter().enumerate() {
        before_source(index, total, &source)?;
        if !source.enabled {
            tracing::info!(
                action = "source.scan.skip",
                source_id = %source.id,
                source_name = %source.name,
                root_path = %source.root_path,
                "跳过已禁用来源"
            );
            continue;
        }

        tracing::info!(
            action = "source.scan.start",
            source_id = %source.id,
            source_name = %source.name,
            root_path = %source.root_path,
            "开始扫描来源"
        );
        let now = Utc::now().to_rfc3339();
        match scan(&source) {
            Ok(assets) => {
                if source.source_origin == SourceOrigin::GitRepo {
                    super::sources::populate_git_metadata_for_source(&mut source);
                }
                source.last_scanned_at = Some(now);
                source.last_scan_status = Some(format!("ok: {} assets", assets.len()));
                persist_source_scan_result_sqlx(pool, &source, &assets).await?;
                tracing::info!(
                    action = "source.scan.success",
                    source_id = %source.id,
                    source_name = %source.name,
                    root_path = %source.root_path,
                    asset_count = assets.len(),
                    "扫描来源成功"
                );
                for asset in &assets {
                    if matches!(asset.kind, AssetKind::Skill) {
                        tracing::info!(
                            action = "skill.scan.success",
                            asset_id = %asset.id,
                            skill_name = %asset.name,
                            source_id = %asset.source_id,
                            relative_path = %asset.relative_path,
                            "扫描到 skill"
                        );
                    }
                }
            }
            Err(error) => {
                let error_message = error.to_string();
                if should_remove_source_on_scan_error(&error_message) {
                    if is_recoverable_git_source(&source) {
                        tracing::warn!(
                            action = "source.scan.missing_local",
                            source_id = %source.id,
                            source_name = %source.name,
                            root_path = %source.root_path,
                            "Git 仓库来源本地目录缺失，标记 missing_local 并保留技能与挂载意图"
                        );
                        source.git_sync_status = Some(GitSyncStatus::MissingLocal);
                        source.last_scanned_at = Some(now);
                        source.last_scan_status =
                            Some("missing_local: local repository checkout not found".to_string());
                        upsert_source_sqlx(pool, &source).await?;
                        continue;
                    }
                    tracing::warn!(
                        action = "source.scan.missing",
                        source_id = %source.id,
                        source_name = %source.name,
                        root_path = %source.root_path,
                        error = %error_message,
                        "来源路径不存在，标记失效"
                    );
                    source.last_scanned_at = Some(now);
                    source.last_scan_status = Some(format!("error: {error_message}"));
                    upsert_source_sqlx(pool, &source).await?;
                    continue;
                }
                source.last_scanned_at = Some(now);
                source.last_scan_status = Some(format!("error: {error_message}"));
                upsert_source_sqlx(pool, &source).await?;
                tracing::error!(
                    action = "source.scan.error",
                    source_id = %source.id,
                    source_name = %source.name,
                    root_path = %source.root_path,
                    error = %error_message,
                    "扫描来源失败"
                );
            }
        }
    }

    Ok(crate::backend::store::load_assets_sqlx(pool, None).await?)
}

pub async fn refresh_all_sources(pool: &SqlitePool) -> AppResult<Vec<Asset>> {
    let sources = crate::backend::store::load_sources_sqlx(pool).await?;
    scan_selected_sources(pool, sources, scan_source).await
}

pub async fn refresh_recorded_assets(pool: &SqlitePool) -> AppResult<Vec<Asset>> {
    let sources = crate::backend::store::load_sources_sqlx(pool).await?;
    let existing_source_ids: HashSet<String> =
        sources.iter().map(|source| source.id.clone()).collect();
    let sources = prune_missing_sources(pool, sources).await?;
    let source_map: HashMap<&str, &Source> = sources
        .iter()
        .map(|source| (source.id.as_str(), source))
        .collect();
    let mut assets_by_source: HashMap<String, Vec<Asset>> = sources
        .iter()
        .map(|source| (source.id.clone(), Vec::new()))
        .collect();
    let mut removed_by_source: HashMap<String, usize> = HashMap::new();
    let mut updated_by_source: HashMap<String, usize> = HashMap::new();
    let mut orphan_source_ids = Vec::new();
    let now = Utc::now().to_rfc3339();

    let assets = crate::backend::store::load_assets_sqlx(pool, None).await?;
    for asset in assets {
        let Some(source) = source_map.get(asset.source_id.as_str()) else {
            // Preserve skills for sources that still exist in `skill_sources`
            // (including `missing_local` git repos waiting for rehydration).
            if !existing_source_ids.contains(&asset.source_id) {
                orphan_source_ids.push(asset.source_id.clone());
            }
            continue;
        };

        match crate::backend::infrastructure::scanner::refresh_recorded_asset(source, &asset, &now)
        {
            Ok(Some(refreshed)) => {
                if refreshed.content_hash != asset.content_hash
                    || refreshed.description != asset.description
                {
                    *updated_by_source.entry(source.id.clone()).or_default() += 1;
                }
                assets_by_source
                    .entry(source.id.clone())
                    .or_default()
                    .push(refreshed);
            }
            Ok(None) => {
                *removed_by_source.entry(source.id.clone()).or_default() += 1;
            }
            Err(_) => {
                assets_by_source
                    .entry(source.id.clone())
                    .or_default()
                    .push(asset);
            }
        }
    }

    for source in sources {
        let retained_assets = assets_by_source.remove(&source.id).unwrap_or_default();
        let retained_count = retained_assets.len();

        let removed_count = removed_by_source.get(&source.id).copied().unwrap_or(0);
        let updated_count = updated_by_source.get(&source.id).copied().unwrap_or(0);
        let mut source = source;
        source.last_scanned_at = Some(now.clone());
        source.last_scan_status = Some(format!(
            "validated: {retained_count} assets, {removed_count} removed, {updated_count} updated"
        ));
        persist_source_scan_result_sqlx(pool, &source, &retained_assets).await?;
    }

    orphan_source_ids.sort();
    orphan_source_ids.dedup();
    for source_id in orphan_source_ids {
        replace_source_assets_sqlx(pool, &source_id, &[]).await?;
    }

    Ok(crate::backend::store::load_assets_sqlx(pool, None).await?)
}

async fn prune_missing_sources(pool: &SqlitePool, sources: Vec<Source>) -> AppResult<Vec<Source>> {
    let mut retained_sources = Vec::new();
    let now = Utc::now().to_rfc3339();
    for mut source in sources {
        if source_root_is_missing(&source) {
            if is_recoverable_git_source(&source) {
                tracing::warn!(
                    action = "source.missing_local",
                    source_id = %source.id,
                    source_name = %source.name,
                    root_path = %source.root_path,
                    "Git 仓库来源本地目录不存在，标记为 missing_local 并保留资产与挂载意图"
                );
                source.git_sync_status = Some(GitSyncStatus::MissingLocal);
                source.last_scanned_at = Some(now.clone());
                source.last_scan_status =
                    Some("missing_local: local repository checkout not found".to_string());
                upsert_source_sqlx(pool, &source).await?;
            } else {
                tracing::warn!(
                    action = "source.missing",
                    source_id = %source.id,
                    source_name = %source.name,
                    root_path = %source.root_path,
                    "来源路径不存在，标记失效并跳过扫描"
                );
                source.last_scanned_at = Some(now.clone());
                source.last_scan_status = Some("error: source path does not exist".to_string());
                upsert_source_sqlx(pool, &source).await?;
            }
        } else {
            retained_sources.push(source);
        }
    }
    Ok(retained_sources)
}

pub(crate) fn is_recoverable_git_source(source: &Source) -> bool {
    source.source_origin == SourceOrigin::GitRepo
        && source
            .git_remote_url
            .as_deref()
            .is_some_and(|url| !url.trim().is_empty())
}

async fn persist_source_scan_result_sqlx(
    pool: &SqlitePool,
    source: &Source,
    assets: &[Asset],
) -> AppResult<()> {
    crate::backend::store::replace_source_assets_sqlx(pool, &source.id, assets).await?;
    Ok(crate::backend::store::upsert_source_sqlx(pool, source).await?)
}

async fn replace_source_assets_sqlx(
    pool: &SqlitePool,
    source_id: &str,
    assets: &[Asset],
) -> AppResult<()> {
    Ok(crate::backend::store::replace_source_assets_sqlx(pool, source_id, assets).await?)
}

async fn upsert_source_sqlx(pool: &SqlitePool, source: &Source) -> AppResult<()> {
    Ok(crate::backend::store::upsert_source_sqlx(pool, source).await?)
}

#[allow(dead_code)]
async fn delete_source_sqlx(pool: &SqlitePool, source_id: &str) -> AppResult<()> {
    Ok(crate::backend::store::delete_source_sqlx(pool, source_id).await?)
}

fn source_root_is_missing(source: &Source) -> bool {
    expand_path(&source.root_path)
        .map(|root| !root.exists())
        .unwrap_or(false)
}

fn should_remove_source_on_scan_error(error: &str) -> bool {
    error.starts_with("source path does not exist:")
}
