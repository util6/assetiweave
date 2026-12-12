//! 统一账号主表与网页同步扩展配置的 SQLite 仓储。
//!
//! 契约：所有路径列只存 ADR-0020 便携锚点形态，仓储层不做路径折叠/展开——
//! 写入方（Application）负责折叠，读取方负责展开。

use crate::backend::domain::{
    Account, AccountAuthType, AccountDomain, AccountListFilter, AccountStatus, WebBrowserEngine,
    WebSyncAccountConfig,
};
use crate::backend::store::{StoreError, StoreResult};
use sqlx::{Row, Sqlite, SqlitePool, Transaction};

const LIST_ACCOUNTS_SQL: &str = r#"
    SELECT id, domain, provider, auth_type, display_name, account_identifier, avatar_url,
           status, last_verified_at, expires_at, last_error_code, last_error_message,
           metadata_json, created_at, updated_at
    FROM accounts
    WHERE tenant_id = ?1
      AND (?2 IS NULL OR domain = ?2)
      AND (?3 IS NULL OR provider = ?3)
      AND (?4 IS NULL OR status = ?4)
      AND (
        ?5 IS NULL
        OR id IN (
            SELECT account_id FROM web_sync_account_configs
            WHERE tenant_id = ?1 AND site_id = ?5
        )
      )
    ORDER BY created_at ASC, id ASC
"#;

const LOAD_ACCOUNT_SQL: &str = r#"
    SELECT id, domain, provider, auth_type, display_name, account_identifier, avatar_url,
           status, last_verified_at, expires_at, last_error_code, last_error_message,
           metadata_json, created_at, updated_at
    FROM accounts
    WHERE tenant_id = ?1 AND id = ?2
"#;

const INSERT_ACCOUNT_SQL: &str = r#"
    INSERT INTO accounts (
        tenant_id, id, domain, provider, auth_type, display_name, account_identifier,
        avatar_url, status, last_verified_at, expires_at, last_error_code,
        last_error_message, metadata_json, created_at, updated_at
    )
    VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
"#;

const UPDATE_ACCOUNT_SQL: &str = r#"
    UPDATE accounts SET
        provider = ?3,
        auth_type = ?4,
        display_name = ?5,
        account_identifier = ?6,
        avatar_url = ?7,
        status = ?8,
        last_verified_at = ?9,
        expires_at = ?10,
        last_error_code = ?11,
        last_error_message = ?12,
        metadata_json = ?13,
        updated_at = ?14
    WHERE tenant_id = ?1 AND id = ?2
"#;

const LIST_WEB_CONFIGS_SQL: &str = r#"
    SELECT account_id, site_id, browser_engine, browser_binary_stored_path,
           profile_stored_path, source_id, keep_alive_enabled,
           keep_alive_interval_hours, last_synced_at
    FROM web_sync_account_configs
    WHERE tenant_id = ?1
    ORDER BY site_id ASC, account_id ASC
"#;

const LOAD_WEB_CONFIG_SQL: &str = r#"
    SELECT account_id, site_id, browser_engine, browser_binary_stored_path,
           profile_stored_path, source_id, keep_alive_enabled,
           keep_alive_interval_hours, last_synced_at
    FROM web_sync_account_configs
    WHERE tenant_id = ?1 AND account_id = ?2
"#;

const LOAD_WEB_CONFIG_BY_SOURCE_SQL: &str = r#"
    SELECT account_id, site_id, browser_engine, browser_binary_stored_path,
           profile_stored_path, source_id, keep_alive_enabled,
           keep_alive_interval_hours, last_synced_at
    FROM web_sync_account_configs
    WHERE tenant_id = ?1 AND source_id = ?2
"#;

const INSERT_WEB_CONFIG_SQL: &str = r#"
    INSERT INTO web_sync_account_configs (
        tenant_id, account_id, site_id, browser_engine, browser_binary_stored_path,
        profile_stored_path, source_id, keep_alive_enabled, keep_alive_interval_hours,
        last_synced_at
    )
    VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
"#;

const UPDATE_WEB_CONFIG_SQL: &str = r#"
    UPDATE web_sync_account_configs SET
        browser_engine = ?3,
        browser_binary_stored_path = ?4,
        profile_stored_path = ?5,
        keep_alive_enabled = ?6,
        keep_alive_interval_hours = ?7,
        last_synced_at = ?8
    WHERE tenant_id = ?1 AND account_id = ?2
"#;

const FIND_WEB_ACCOUNT_BY_IDENTIFIER_SQL: &str = r#"
    SELECT a.id, a.domain, a.provider, a.auth_type, a.display_name, a.account_identifier,
           a.avatar_url, a.status, a.last_verified_at, a.expires_at, a.last_error_code,
           a.last_error_message, a.metadata_json, a.created_at, a.updated_at
    FROM accounts a
    INNER JOIN web_sync_account_configs w
        ON w.tenant_id = a.tenant_id AND w.account_id = a.id
    WHERE a.tenant_id = ?1
      AND a.domain = 'web'
      AND w.site_id = ?2
      AND LOWER(TRIM(a.account_identifier)) = LOWER(TRIM(?3))
    ORDER BY a.created_at ASC, a.id ASC
    LIMIT 1
"#;

pub async fn list_accounts_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    filter: &AccountListFilter,
) -> StoreResult<Vec<Account>> {
    let domain = filter.domain.map(|value| value.as_str().to_string());
    let status = filter.status.map(|value| value.as_str().to_string());
    let rows = sqlx::query(LIST_ACCOUNTS_SQL)
        .bind(tenant_id)
        .bind(domain.as_deref())
        .bind(filter.provider.as_deref())
        .bind(status.as_deref())
        .bind(filter.site_id.as_deref())
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?;
    rows.iter().map(map_account).collect()
}

pub async fn load_account_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    account_id: &str,
) -> StoreResult<Option<Account>> {
    sqlx::query(LOAD_ACCOUNT_SQL)
        .bind(tenant_id)
        .bind(account_id)
        .fetch_optional(pool)
        .await
        .map_err(StoreError::external)?
        .as_ref()
        .map(map_account)
        .transpose()
}

pub async fn load_account_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    tenant_id: &str,
    account_id: &str,
) -> StoreResult<Option<Account>> {
    sqlx::query(LOAD_ACCOUNT_SQL)
        .bind(tenant_id)
        .bind(account_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(StoreError::external)?
        .as_ref()
        .map(map_account)
        .transpose()
}

pub async fn insert_account_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    tenant_id: &str,
    account: &Account,
) -> StoreResult<()> {
    sqlx::query(INSERT_ACCOUNT_SQL)
        .bind(tenant_id)
        .bind(&account.id)
        .bind(account.domain.as_str())
        .bind(&account.provider)
        .bind(account.auth_type.as_str())
        .bind(&account.display_name)
        .bind(&account.account_identifier)
        .bind(&account.avatar_url)
        .bind(account.status.as_str())
        .bind(&account.last_verified_at)
        .bind(&account.expires_at)
        .bind(&account.last_error_code)
        .bind(&account.last_error_message)
        .bind(&account.metadata_json)
        .bind(&account.created_at)
        .bind(&account.updated_at)
        .execute(&mut **tx)
        .await
        .map_err(StoreError::external)?;
    // #345: one logical account write → one `accounts` bump, same transaction.
    crate::backend::store::bump_state_revision_sqlx(
        tx,
        tenant_id,
        crate::backend::domain::StateDomain::Accounts,
    )
    .await
    .map_err(StoreError::external)?;
    Ok(())
}

pub async fn update_account_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    tenant_id: &str,
    account: &Account,
) -> StoreResult<()> {
    let result = sqlx::query(UPDATE_ACCOUNT_SQL)
        .bind(tenant_id)
        .bind(&account.id)
        .bind(&account.provider)
        .bind(account.auth_type.as_str())
        .bind(&account.display_name)
        .bind(&account.account_identifier)
        .bind(&account.avatar_url)
        .bind(account.status.as_str())
        .bind(&account.last_verified_at)
        .bind(&account.expires_at)
        .bind(&account.last_error_code)
        .bind(&account.last_error_message)
        .bind(&account.metadata_json)
        .bind(&account.updated_at)
        .execute(&mut **tx)
        .await
        .map_err(StoreError::external)?;
    if result.rows_affected() == 0 {
        return Err(StoreError::NotFound(format!(
            "account not found: {}",
            account.id
        )));
    }
    // #345: status / login / logout changes are `accounts` writes.
    crate::backend::store::bump_state_revision_sqlx(
        tx,
        tenant_id,
        crate::backend::domain::StateDomain::Accounts,
    )
    .await
    .map_err(StoreError::external)?;
    Ok(())
}

pub async fn delete_account_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    tenant_id: &str,
    account_id: &str,
) -> StoreResult<()> {
    // 外键级联负责清理 `web_sync_account_configs`，这里不重复删除以保持单一入口。
    let result = sqlx::query("DELETE FROM accounts WHERE tenant_id = ?1 AND id = ?2")
        .bind(tenant_id)
        .bind(account_id)
        .execute(&mut **tx)
        .await
        .map_err(StoreError::external)?;
    if result.rows_affected() > 0 {
        crate::backend::store::bump_state_revision_sqlx(
            &mut *tx,
            tenant_id,
            crate::backend::domain::StateDomain::Accounts,
        )
        .await
        .map_err(StoreError::external)?;
    }
    Ok(())
}

pub async fn list_web_sync_configs_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
) -> StoreResult<Vec<WebSyncAccountConfig>> {
    let rows = sqlx::query(LIST_WEB_CONFIGS_SQL)
        .bind(tenant_id)
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?;
    rows.iter().map(map_web_config).collect()
}

pub async fn load_web_sync_config_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    account_id: &str,
) -> StoreResult<Option<WebSyncAccountConfig>> {
    sqlx::query(LOAD_WEB_CONFIG_SQL)
        .bind(tenant_id)
        .bind(account_id)
        .fetch_optional(pool)
        .await
        .map_err(StoreError::external)?
        .as_ref()
        .map(map_web_config)
        .transpose()
}

pub async fn load_web_sync_config_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    tenant_id: &str,
    account_id: &str,
) -> StoreResult<Option<WebSyncAccountConfig>> {
    sqlx::query(LOAD_WEB_CONFIG_SQL)
        .bind(tenant_id)
        .bind(account_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(StoreError::external)?
        .as_ref()
        .map(map_web_config)
        .transpose()
}

/// 按对话来源反查绑定的网页账号配置，用于存量迁移的幂等判定。
pub async fn find_web_sync_config_by_source_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    source_id: &str,
) -> StoreResult<Option<WebSyncAccountConfig>> {
    sqlx::query(LOAD_WEB_CONFIG_BY_SOURCE_SQL)
        .bind(tenant_id)
        .bind(source_id)
        .fetch_optional(pool)
        .await
        .map_err(StoreError::external)?
        .as_ref()
        .map(map_web_config)
        .transpose()
}

pub async fn insert_web_sync_config_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    tenant_id: &str,
    config: &WebSyncAccountConfig,
) -> StoreResult<()> {
    sqlx::query(INSERT_WEB_CONFIG_SQL)
        .bind(tenant_id)
        .bind(&config.account_id)
        .bind(&config.site_id)
        .bind(config.browser_engine.map(WebBrowserEngine::as_str))
        .bind(&config.browser_binary_stored_path)
        .bind(&config.profile_stored_path)
        .bind(&config.source_id)
        .bind(if config.keep_alive_enabled { 1 } else { 0 })
        .bind(config.keep_alive_interval_hours)
        .bind(&config.last_synced_at)
        .execute(&mut **tx)
        .await
        .map_err(StoreError::external)?;
    Ok(())
}

pub async fn update_web_sync_config_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    tenant_id: &str,
    config: &WebSyncAccountConfig,
) -> StoreResult<()> {
    let result = sqlx::query(UPDATE_WEB_CONFIG_SQL)
        .bind(tenant_id)
        .bind(&config.account_id)
        .bind(config.browser_engine.map(WebBrowserEngine::as_str))
        .bind(&config.browser_binary_stored_path)
        .bind(&config.profile_stored_path)
        .bind(if config.keep_alive_enabled { 1 } else { 0 })
        .bind(config.keep_alive_interval_hours)
        .bind(&config.last_synced_at)
        .execute(&mut **tx)
        .await
        .map_err(StoreError::external)?;
    if result.rows_affected() == 0 {
        return Err(StoreError::NotFound(format!(
            "web sync config not found for account: {}",
            config.account_id
        )));
    }
    Ok(())
}

pub async fn find_web_account_by_identifier_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    site_id: &str,
    account_identifier: &str,
) -> StoreResult<Option<Account>> {
    let trimmed = account_identifier.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    sqlx::query(FIND_WEB_ACCOUNT_BY_IDENTIFIER_SQL)
        .bind(tenant_id)
        .bind(site_id)
        .bind(trimmed)
        .fetch_optional(pool)
        .await
        .map_err(StoreError::external)?
        .as_ref()
        .map(map_account)
        .transpose()
}

fn map_account(row: &sqlx::sqlite::SqliteRow) -> StoreResult<Account> {
    let domain: String = row.try_get("domain").map_err(StoreError::external)?;
    let auth_type: String = row.try_get("auth_type").map_err(StoreError::external)?;
    let status: String = row.try_get("status").map_err(StoreError::external)?;
    Ok(Account {
        id: row.try_get("id").map_err(StoreError::external)?,
        domain: AccountDomain::parse(&domain)
            .ok_or_else(|| StoreError::Validation(format!("unknown account domain: {domain}")))?,
        provider: row.try_get("provider").map_err(StoreError::external)?,
        auth_type: AccountAuthType::parse(&auth_type).ok_or_else(|| {
            StoreError::Validation(format!("unknown account auth type: {auth_type}"))
        })?,
        display_name: row.try_get("display_name").map_err(StoreError::external)?,
        account_identifier: row
            .try_get("account_identifier")
            .map_err(StoreError::external)?,
        avatar_url: row.try_get("avatar_url").map_err(StoreError::external)?,
        status: AccountStatus::parse(&status)
            .ok_or_else(|| StoreError::Validation(format!("unknown account status: {status}")))?,
        last_verified_at: row
            .try_get("last_verified_at")
            .map_err(StoreError::external)?,
        expires_at: row.try_get("expires_at").map_err(StoreError::external)?,
        last_error_code: row
            .try_get("last_error_code")
            .map_err(StoreError::external)?,
        last_error_message: row
            .try_get("last_error_message")
            .map_err(StoreError::external)?,
        metadata_json: row.try_get("metadata_json").map_err(StoreError::external)?,
        created_at: row.try_get("created_at").map_err(StoreError::external)?,
        updated_at: row.try_get("updated_at").map_err(StoreError::external)?,
    })
}

fn map_web_config(row: &sqlx::sqlite::SqliteRow) -> StoreResult<WebSyncAccountConfig> {
    let engine: Option<String> = row
        .try_get("browser_engine")
        .map_err(StoreError::external)?;
    let browser_engine = match engine.as_deref() {
        None => None,
        Some(value) => Some(WebBrowserEngine::parse(value).ok_or_else(|| {
            StoreError::Validation(format!("unknown web browser engine: {value}"))
        })?),
    };
    let keep_alive_enabled: i64 = row
        .try_get("keep_alive_enabled")
        .map_err(StoreError::external)?;
    Ok(WebSyncAccountConfig {
        account_id: row.try_get("account_id").map_err(StoreError::external)?,
        site_id: row.try_get("site_id").map_err(StoreError::external)?,
        browser_engine,
        browser_binary_stored_path: row
            .try_get("browser_binary_stored_path")
            .map_err(StoreError::external)?,
        profile_stored_path: row
            .try_get("profile_stored_path")
            .map_err(StoreError::external)?,
        source_id: row.try_get("source_id").map_err(StoreError::external)?,
        keep_alive_enabled: keep_alive_enabled != 0,
        keep_alive_interval_hours: row
            .try_get("keep_alive_interval_hours")
            .map_err(StoreError::external)?,
        last_synced_at: row
            .try_get("last_synced_at")
            .map_err(StoreError::external)?,
    })
}

#[cfg(test)]
#[path = "account_repo_tests.rs"]
mod tests;
