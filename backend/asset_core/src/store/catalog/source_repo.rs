use crate::backend::domain::{
    AssetKind, GitSyncStatus, Source, SourceKind, SourceOrigin, SourceScannerKind,
};
use crate::backend::store::{StoreError, StoreResult};
use chrono::Utc;
use sqlx::{Sqlite, SqlitePool, Transaction};

use super::{
    codec::{decode_json_app, encode_enum_app, encode_json_app},
    sql,
};

#[derive(sqlx::FromRow)]
struct SourceRow {
    id: String,
    name: String,
    origin_type: String,
    provider_id: Option<String>,
    root_path: String,
    repo_root: Option<String>,
    scan_subpath: String,
    git_remote_url: Option<String>,
    git_branch: Option<String>,
    git_commit_sha: Option<String>,
    git_last_fetched_at: Option<String>,
    git_sync_status: Option<String>,
    include_globs_json: String,
    exclude_globs_json: String,
    enabled: i64,
    priority: i32,
    last_scanned_at: Option<String>,
    last_scan_status: Option<String>,
}

fn encode_origin_type(origin: SourceOrigin) -> &'static str {
    match origin {
        SourceOrigin::GitRepo => "git_repo",
        SourceOrigin::AssetiweaveLibrary => "library",
        SourceOrigin::AssetiweaveSystem => "system",
        SourceOrigin::AppTarget | SourceOrigin::AppLocal => "app_import",
        SourceOrigin::LocalFolder | SourceOrigin::Custom => "local_folder",
    }
}

fn decode_origin_type(value: &str) -> StoreResult<SourceOrigin> {
    match value {
        "git_repo" => Ok(SourceOrigin::GitRepo),
        "library" => Ok(SourceOrigin::AssetiweaveLibrary),
        "system" => Ok(SourceOrigin::AssetiweaveSystem),
        "app_import" => Ok(SourceOrigin::AppTarget),
        "local_folder" => Ok(SourceOrigin::LocalFolder),
        other => Err(StoreError::Validation(format!(
            "unsupported skill_sources.origin_type: {other}"
        ))),
    }
}

fn effective_provider_id(source: &Source) -> StoreResult<Option<String>> {
    if let Some(provider_id) = source
        .origin_provider_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return Ok(Some(provider_id.to_string()));
    }
    match source.origin_app_kind {
        Some(kind) => Ok(Some(encode_enum_app(kind)?)),
        None => Ok(None),
    }
}

#[derive(PartialEq, Eq)]
struct PersistedSourceProjection {
    id: String,
    name: String,
    origin_type: &'static str,
    provider_id: Option<String>,
    root_path: String,
    repo_root: Option<String>,
    scan_subpath: String,
    git_remote_url: Option<String>,
    git_branch: Option<String>,
    git_commit_sha: Option<String>,
    git_last_fetched_at: Option<String>,
    git_sync_status: Option<&'static str>,
    include_globs: Vec<String>,
    exclude_globs: Vec<String>,
    enabled: bool,
    priority: i32,
    last_scanned_at: Option<String>,
    last_scan_status: Option<String>,
}

fn persisted_projection(source: &Source) -> StoreResult<PersistedSourceProjection> {
    Ok(PersistedSourceProjection {
        id: source.id.clone(),
        name: source.name.clone(),
        origin_type: encode_origin_type(source.source_origin),
        provider_id: effective_provider_id(source)?,
        root_path: source.root_path.clone(),
        repo_root: source.repo_root.clone(),
        scan_subpath: source.scan_root.clone(),
        git_remote_url: source.git_remote_url.clone(),
        git_branch: source.git_branch.clone(),
        git_commit_sha: source.git_commit_sha.clone(),
        git_last_fetched_at: source.git_last_fetched_at.clone(),
        git_sync_status: source.git_sync_status.map(|status| status.as_str()),
        include_globs: source.include_globs.clone(),
        exclude_globs: source.exclude_globs.clone(),
        enabled: source.enabled,
        priority: source.priority,
        last_scanned_at: source.last_scanned_at.clone(),
        last_scan_status: source.last_scan_status.clone(),
    })
}

impl TryFrom<SourceRow> for Source {
    type Error = StoreError;

    fn try_from(row: SourceRow) -> Result<Self, Self::Error> {
        let source_origin = decode_origin_type(&row.origin_type)?;
        let kind = match source_origin {
            SourceOrigin::GitRepo if row.repo_root.is_some() => SourceKind::Import,
            SourceOrigin::AppTarget | SourceOrigin::AppLocal => SourceKind::Import,
            _ => SourceKind::Local,
        };
        let origin_app_kind = row
            .provider_id
            .as_deref()
            .and_then(|provider| serde_json::from_value(serde_json::Value::String(provider.to_string())).ok());

        let git_sync_status = row
            .git_sync_status
            .as_deref()
            .map(|raw| {
                GitSyncStatus::from_db_str(raw).ok_or_else(|| {
                    StoreError::Validation(format!(
                        "unsupported skill_sources.git_sync_status: {raw}"
                    ))
                })
            })
            .transpose()?;

        Ok(Source {
            id: row.id,
            name: row.name,
            kind,
            root_path: row.root_path,
            scanner_kind: SourceScannerKind::Skill,
            source_origin,
            repo_root: row.repo_root,
            scan_root: row.scan_subpath,
            git_remote_url: row.git_remote_url,
            git_branch: row.git_branch,
            git_commit_sha: row.git_commit_sha,
            git_last_fetched_at: row.git_last_fetched_at,
            git_sync_status,
            origin_app_kind,
            origin_provider_id: row.provider_id,
            include_globs: decode_json_app(row.include_globs_json)?,
            exclude_globs: decode_json_app(row.exclude_globs_json)?,
            default_kind: Some(AssetKind::Skill),
            enabled: row.enabled == 1,
            priority: row.priority,
            last_scanned_at: row.last_scanned_at,
            last_scan_status: row.last_scan_status,
        })
    }
}

pub async fn load_sources_sqlx(pool: &SqlitePool) -> StoreResult<Vec<Source>> {
    let rows = sqlx::query_as::<_, SourceRow>(sql::LIST_SOURCES)
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?;
    rows.into_iter().map(Source::try_from).collect()
}

pub async fn load_skill_sources_sqlx(pool: &SqlitePool) -> StoreResult<Vec<Source>> {
    let rows = sqlx::query_as::<_, SourceRow>(sql::LIST_SKILL_SOURCES)
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?;
    rows.into_iter().map(Source::try_from).collect()
}

pub async fn load_source_sqlx(pool: &SqlitePool, source_id: &str) -> StoreResult<Option<Source>> {
    sqlx::query_as::<_, SourceRow>(sql::LOAD_SOURCE)
        .bind(source_id)
        .fetch_optional(pool)
        .await
        .map_err(StoreError::external)?
        .map(Source::try_from)
        .transpose()
}

pub async fn upsert_source_sqlx(pool: &SqlitePool, source: &Source) -> StoreResult<()> {
    let mut tx = crate::backend::store::begin_immediate(pool).await?;
    if !upsert_source_tx(&mut tx, source).await? {
        return Ok(());
    }
    crate::backend::store::bump_state_revision_sqlx(
        &mut tx,
        crate::backend::domain::StateDomain::Skills,
    )
    .await
    .map_err(StoreError::external)?;
    tx.commit().await.map_err(StoreError::external)
}

pub async fn persist_source_scan_result_sqlx(
    pool: &SqlitePool,
    source: &Source,
    assets: &[crate::backend::domain::Asset],
) -> StoreResult<()> {
    let mut tx = crate::backend::store::begin_immediate(pool).await?;
    super::asset_repo::replace_source_assets_tx(&mut tx, &source.id, assets).await?;
    let _ = upsert_source_tx(&mut tx, source).await?;
    crate::backend::store::bump_state_revision_sqlx(
        &mut tx,
        crate::backend::domain::StateDomain::Skills,
    )
    .await
    .map_err(StoreError::external)?;
    tx.commit().await.map_err(StoreError::external)
}

async fn upsert_source_tx(tx: &mut Transaction<'_, Sqlite>, source: &Source) -> StoreResult<bool> {
    // Adding / updating / scanning a skill source is a `skills` write; only bump when
    // persisted fields actually changed so idempotent normalization stays write-free.
    let existing = sqlx::query_as::<_, SourceRow>(sql::LOAD_SOURCE)
        .bind(&source.id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(StoreError::external)?
        .map(Source::try_from)
        .transpose()?;
    let incoming_projection = persisted_projection(source)?;
    let existing_projection = existing.as_ref().map(persisted_projection).transpose()?;
    if existing_projection.as_ref() == Some(&incoming_projection) {
        return Ok(false);
    }

    let now = Utc::now().to_rfc3339();
    sqlx::query(sql::UPSERT_SOURCE)
        .bind(&source.id)
        .bind(&source.name)
        .bind(incoming_projection.origin_type)
        .bind(&incoming_projection.provider_id)
        .bind(&source.root_path)
        .bind(&source.repo_root)
        .bind(&source.scan_root)
        .bind(&source.git_remote_url)
        .bind(&source.git_branch)
        .bind(&source.git_commit_sha)
        .bind(&source.git_last_fetched_at)
        .bind(incoming_projection.git_sync_status)
        .bind(encode_json_app(&source.include_globs)?)
        .bind(encode_json_app(&source.exclude_globs)?)
        .bind(if source.enabled { 1 } else { 0 })
        .bind(source.priority)
        .bind(&source.last_scanned_at)
        .bind(&source.last_scan_status)
        .bind(&now)
        .bind(&now)
        .execute(&mut **tx)
        .await
        .map_err(StoreError::external)?;
    Ok(true)
}

pub async fn delete_source_sqlx(pool: &SqlitePool, id: &str) -> StoreResult<()> {
    let mut tx = crate::backend::store::begin_immediate(pool).await?;
    let deleted = sqlx::query(sql::DELETE_SOURCE)
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(StoreError::external)?
        .rows_affected();
    if deleted > 0 {
        crate::backend::store::bump_state_revision_sqlx(
            &mut tx,
            crate::backend::domain::StateDomain::Skills,
        )
        .await
        .map_err(StoreError::external)?;
    }
    tx.commit().await.map_err(StoreError::external)
}

#[cfg(test)]
#[path = "source_repo_tests.rs"]
mod tests;
