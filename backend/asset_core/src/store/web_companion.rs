//! 伴侣配对注册表（本机全局作用域，无 `tenant_id`）的 SQLite 仓储（#410）。
//!
//! 契约：表内只保存令牌的 **SHA-256 十六进制摘要**与首次配对锁定的扩展 `Origin`，
//! 明文令牌只在 `/v1/pair` 响应里出现一次，永不落盘、永不进日志。
//!
//! 该表是本机全局表（与 `plugin_enablements` 同类），因此每一次结构性写操作都必须在
//! 同一 SQLite 事务内用 `bump_state_revision_sqlx` 推进 `settings` 域修订（ADR-0025 / ADR-0027）。

use crate::backend::domain::StateDomain;
use crate::backend::store::{StoreError, StoreResult};
use sqlx::{Row, SqlitePool};

/// 一条已配对的伴侣扩展实例。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebCompanionPairing {
    pub instance_id: String,
    pub token_sha256: String,
    pub locked_origin: String,
    pub browser: String,
    pub profile_label: Option<String>,
    pub extension_version: String,
    pub paired_at: String,
    pub last_seen_at: String,
}

const SELECT_BY_TOKEN_SQL: &str = r#"
    SELECT instance_id, token_sha256, locked_origin, browser, profile_label,
           extension_version, paired_at, last_seen_at
    FROM web_companion_pairings
    WHERE token_sha256 = ?1
    LIMIT 1
"#;

const SELECT_ALL_SQL: &str = r#"
    SELECT instance_id, token_sha256, locked_origin, browser, profile_label,
           extension_version, paired_at, last_seen_at
    FROM web_companion_pairings
    ORDER BY paired_at ASC, instance_id ASC
"#;

fn map_pairing(row: &sqlx::sqlite::SqliteRow) -> StoreResult<WebCompanionPairing> {
    Ok(WebCompanionPairing {
        instance_id: row.try_get("instance_id").map_err(StoreError::external)?,
        token_sha256: row.try_get("token_sha256").map_err(StoreError::external)?,
        locked_origin: row.try_get("locked_origin").map_err(StoreError::external)?,
        browser: row.try_get("browser").map_err(StoreError::external)?,
        profile_label: row.try_get("profile_label").map_err(StoreError::external)?,
        extension_version: row
            .try_get("extension_version")
            .map_err(StoreError::external)?,
        paired_at: row.try_get("paired_at").map_err(StoreError::external)?,
        last_seen_at: row.try_get("last_seen_at").map_err(StoreError::external)?,
    })
}

/// 新增一条配对记录；同一事务内推进全部租户的 `settings` 修订。
pub async fn insert_web_companion_pairing_sqlx(
    pool: &SqlitePool,
    pairing: &WebCompanionPairing,
) -> StoreResult<()> {
    let mut tx = crate::backend::store::begin_immediate(pool).await?;
    sqlx::query(
        r#"
        INSERT INTO web_companion_pairings (
            instance_id, token_sha256, locked_origin, browser, profile_label,
            extension_version, paired_at, last_seen_at
        )
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
        "#,
    )
    .bind(&pairing.instance_id)
    .bind(&pairing.token_sha256)
    .bind(&pairing.locked_origin)
    .bind(&pairing.browser)
    .bind(&pairing.profile_label)
    .bind(&pairing.extension_version)
    .bind(&pairing.paired_at)
    .bind(&pairing.last_seen_at)
    .execute(&mut *tx)
    .await
    .map_err(StoreError::external)?;
    bump_settings_revision(&mut tx).await?;
    tx.commit().await.map_err(StoreError::external)?;
    Ok(())
}

/// 按令牌摘要反查实例；`None` 表示令牌无效或已被撤销。
pub async fn find_web_companion_pairing_by_token_sha256_sqlx(
    pool: &SqlitePool,
    token_sha256: &str,
) -> StoreResult<Option<WebCompanionPairing>> {
    let sql = SELECT_BY_TOKEN_SQL;
    sqlx::query(sql)
        .bind(token_sha256)
        .fetch_optional(pool)
        .await
        .map_err(StoreError::external)?
        .as_ref()
        .map(map_pairing)
        .transpose()
}

/// 列出全部已配对实例（按配对时间升序）。
pub async fn list_web_companion_pairings_sqlx(
    pool: &SqlitePool,
) -> StoreResult<Vec<WebCompanionPairing>> {
    let sql = SELECT_ALL_SQL;
    let rows = sqlx::query(sql)
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?;
    rows.iter().map(map_pairing).collect()
}

/// 撤销（解绑）一个实例；返回是否确有行被删除。
pub async fn delete_web_companion_pairing_sqlx(
    pool: &SqlitePool,
    instance_id: &str,
) -> StoreResult<bool> {
    let mut tx = crate::backend::store::begin_immediate(pool).await?;
    let result = sqlx::query("DELETE FROM web_companion_pairings WHERE instance_id = ?1")
        .bind(instance_id)
        .execute(&mut *tx)
        .await
        .map_err(StoreError::external)?;
    let removed = result.rows_affected() > 0;
    if removed {
        bump_settings_revision(&mut tx).await?;
    }
    tx.commit().await.map_err(StoreError::external)?;
    Ok(removed)
}

/// 刷新实例的最近活跃时间；纯心跳写，不推进任何修订。
pub async fn touch_web_companion_pairing_sqlx(
    pool: &SqlitePool,
    instance_id: &str,
    last_seen_at: &str,
) -> StoreResult<()> {
    sqlx::query("UPDATE web_companion_pairings SET last_seen_at = ?2 WHERE instance_id = ?1")
        .bind(instance_id)
        .bind(last_seen_at)
        .execute(pool)
        .await
        .map_err(StoreError::external)?;
    Ok(())
}

async fn bump_settings_revision(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> StoreResult<()> {
    crate::backend::store::bump_state_revision_sqlx(tx, StateDomain::Settings)
        .await
        .map(|_| ())
}

#[cfg(test)]
#[path = "web_companion_tests.rs"]
mod tests;
