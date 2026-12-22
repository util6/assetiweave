use sqlx::{FromRow, SqlitePool};

use asset_core::store::StoreResult;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[allow(dead_code)]
pub struct ExtensionCatalogRelease {
    pub catalog_source: String,
    pub extension_id: String,
    pub version: String,
    pub capability_kind: String,
    pub target_id: String,
    pub display_name: String,
    pub publisher: String,
    pub channel: String,
    pub released_at: Option<String>,
    pub artifact_url: String,
    pub artifact_size: Option<i64>,
    pub artifact_sha256: Option<String>,
    pub release_meta_json: String,
    pub fetched_at: String,
}

#[derive(Debug, FromRow)]
#[allow(dead_code)]
pub struct ExtensionCatalogReleaseRow {
    pub catalog_source: String,
    pub extension_id: String,
    pub version: String,
    pub capability_kind: String,
    pub target_id: String,
    pub display_name: String,
    pub publisher: String,
    pub channel: String,
    pub released_at: Option<String>,
    pub artifact_url: String,
    pub artifact_size: Option<i64>,
    pub artifact_sha256: Option<String>,
    pub release_meta_json: String,
    pub fetched_at: String,
}

impl From<ExtensionCatalogReleaseRow> for ExtensionCatalogRelease {
    fn from(row: ExtensionCatalogReleaseRow) -> Self {
        Self {
            catalog_source: row.catalog_source,
            extension_id: row.extension_id,
            version: row.version,
            capability_kind: row.capability_kind,
            target_id: row.target_id,
            display_name: row.display_name,
            publisher: row.publisher,
            channel: row.channel,
            released_at: row.released_at,
            artifact_url: row.artifact_url,
            artifact_size: row.artifact_size,
            artifact_sha256: row.artifact_sha256,
            release_meta_json: row.release_meta_json,
            fetched_at: row.fetched_at,
        }
    }
}

#[allow(dead_code)]
pub struct ExtensionCatalogReleaseRepository {
    pool: SqlitePool,
}

#[allow(dead_code)]
impl ExtensionCatalogReleaseRepository {
    #[allow(dead_code)]
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }

    pub async fn batch_upsert(&self, releases: &[ExtensionCatalogRelease]) -> StoreResult<()> {
        let mut tx = asset_core::store::begin_immediate(&self.pool).await?;
        for release in releases {
            sqlx::query(
                r#"
                INSERT INTO app_extension_catalog_releases (
                    catalog_source, extension_id, version, capability_kind, target_id,
                    display_name, publisher, channel, released_at, artifact_url,
                    artifact_size, artifact_sha256, release_meta_json, fetched_at
                ) VALUES (
                    ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14
                )
                ON CONFLICT(catalog_source, extension_id, version) DO UPDATE SET
                    capability_kind = excluded.capability_kind,
                    target_id = excluded.target_id,
                    display_name = excluded.display_name,
                    publisher = excluded.publisher,
                    channel = excluded.channel,
                    released_at = excluded.released_at,
                    artifact_url = excluded.artifact_url,
                    artifact_size = excluded.artifact_size,
                    artifact_sha256 = excluded.artifact_sha256,
                    release_meta_json = excluded.release_meta_json,
                    fetched_at = excluded.fetched_at
                "#,
            )
            .bind(&release.catalog_source)
            .bind(&release.extension_id)
            .bind(&release.version)
            .bind(&release.capability_kind)
            .bind(&release.target_id)
            .bind(&release.display_name)
            .bind(&release.publisher)
            .bind(&release.channel)
            .bind(&release.released_at)
            .bind(&release.artifact_url)
            .bind(release.artifact_size)
            .bind(&release.artifact_sha256)
            .bind(&release.release_meta_json)
            .bind(&release.fetched_at)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn list_by_capability(
        &self,
        capability_kind: &str,
    ) -> StoreResult<Vec<ExtensionCatalogRelease>> {
        let rows = sqlx::query_as::<_, ExtensionCatalogReleaseRow>(
            r#"
            SELECT
                catalog_source, extension_id, version, capability_kind, target_id,
                display_name, publisher, channel, released_at, artifact_url,
                artifact_size, artifact_sha256, release_meta_json, fetched_at
            FROM app_extension_catalog_releases
            WHERE capability_kind = ?1
            ORDER BY extension_id ASC, released_at DESC, version DESC
            "#,
        )
        .bind(capability_kind)
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(ExtensionCatalogRelease::from)
            .collect())
    }

    pub async fn get_latest_by_target(
        &self,
        capability_kind: &str,
        target_id: &str,
    ) -> StoreResult<Option<ExtensionCatalogRelease>> {
        let row = sqlx::query_as::<_, ExtensionCatalogReleaseRow>(
            r#"
            SELECT
                catalog_source, extension_id, version, capability_kind, target_id,
                display_name, publisher, channel, released_at, artifact_url,
                artifact_size, artifact_sha256, release_meta_json, fetched_at
            FROM app_extension_catalog_releases
            WHERE capability_kind = ?1 AND target_id = ?2
            ORDER BY released_at DESC, version DESC
            LIMIT 1
            "#,
        )
        .bind(capability_kind)
        .bind(target_id)
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(ExtensionCatalogRelease::from))
    }

    pub async fn get_latest_etag(&self, catalog_source: &str) -> StoreResult<Option<String>> {
        let row = sqlx::query_as::<_, ExtensionCatalogReleaseRow>(
            r#"
            SELECT
                catalog_source, extension_id, version, capability_kind, target_id,
                display_name, publisher, channel, released_at, artifact_url,
                artifact_size, artifact_sha256, release_meta_json, fetched_at
            FROM app_extension_catalog_releases
            WHERE catalog_source = ?1
            ORDER BY fetched_at DESC
            LIMIT 1
            "#,
        )
        .bind(catalog_source)
        .fetch_optional(&self.pool)
        .await?;

        if let Some(release) = row {
            if let Ok(meta) = release.release_meta_json.parse::<serde_json::Value>() {
                if let Some(etag) = meta.get("etag").and_then(|v| v.as_str()) {
                    return Ok(Some(etag.to_string()));
                }
            }
        }
        Ok(None)
    }

    #[allow(dead_code)]
    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    pub async fn count_by_capability(&self, capability_kind: &str) -> StoreResult<i64> {
        let count: (i64,) = sqlx::query_as(
            "SELECT count(*) FROM app_extension_catalog_releases WHERE capability_kind = ?1",
        )
        .bind(capability_kind)
        .fetch_one(&self.pool)
        .await?;
        Ok(count.0)
    }
}

#[cfg(test)]
#[path = "extension_catalog_releases_tests.rs"]
mod tests;
