//! `companion_bridge` 网页账号的幂等匹配与自动建号（#410）。
//!
//! 匹配键是 `(site_id, LOWER(TRIM(account_identifier)))`；命中即复用既有账号
//! （包括迁移升级而来的存量账号，因此同邮箱天然续接同一历史流），未命中则
//! 自动建号：账号主行 + `web_sync_account_configs` + `conversation_streams`
//! 三者落在同一个 `BEGIN IMMEDIATE` 事务里。
//!
//! 被用户手动停用（`Disabled`）的账号绝不越权改回 `Active`。

use crate::backend::application::accounts::params::WebAccountCreateParams;
use crate::backend::application::{AppError, AppResult, AppService};
use crate::backend::domain::{
    provider_for_site_id, Account, AccountAuthType, AccountDomain, AccountStatus, StateDomain,
};
use chrono::Utc;
use uuid::Uuid;

/// 幂等匹配或自动创建 `companion_bridge` 网页账号。
pub(crate) async fn resolve_or_create_companion_account(
    service: &AppService,
    site_id: &str,
    account_identifier: &str,
    display_name: Option<&str>,
    avatar_url: Option<&str>,
) -> AppResult<Account> {
    let site_id = site_id.trim();
    let identifier = account_identifier.trim();
    if site_id.is_empty() {
        return Err(AppError::Validation(
            "site_id must not be empty".to_string(),
        ));
    }
    if identifier.is_empty() {
        return Err(AppError::Validation(
            "account_identifier must not be empty".to_string(),
        ));
    }
    let pool = service.pool();
    let tenant_id = service.tenant_id();

    if let Some(existing) = crate::backend::store::find_web_account_by_identifier_sqlx(
        pool, tenant_id, site_id, identifier,
    )
    .await
    .map_err(AppError::Store)?
    {
        return refresh_identity(service, existing, display_name, avatar_url).await;
    }

    let now = Utc::now().to_rfc3339();
    let account = Account {
        id: Uuid::new_v4().to_string(),
        domain: AccountDomain::Web,
        provider: provider_for_site_id(site_id),
        auth_type: AccountAuthType::CompanionBridge,
        display_name: display_name
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or(identifier)
            .to_string(),
        account_identifier: Some(identifier.to_string()),
        avatar_url: avatar_url
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string),
        status: AccountStatus::Active,
        last_verified_at: None,
        expires_at: None,
        last_error_code: None,
        last_error_message: None,
        metadata_json: None,
        created_at: now.clone(),
        updated_at: now,
    };
    let plan = service
        .plan_web_binding(
            &account,
            &WebAccountCreateParams {
                site_id: site_id.to_string(),
                source_id: None,
                source_name: None,
                source_location: None,
                browser_engine: None,
                browser_binary_path: None,
                keep_alive_enabled: false,
                keep_alive_interval_hours: None,
            },
        )
        .await?;

    let mut tx = crate::backend::store::begin_immediate(pool)
        .await
        .map_err(AppError::Store)?;
    crate::backend::store::insert_account_sqlx_tx(&mut tx, tenant_id, &account)
        .await
        .map_err(AppError::Store)?;
    crate::backend::store::upsert_conversation_stream_sqlx_tx(&mut tx, tenant_id, &plan.source)
        .await
        .map_err(AppError::Store)?;
    crate::backend::store::insert_web_sync_config_sqlx_tx(&mut tx, tenant_id, &plan.config)
        .await
        .map_err(AppError::Store)?;
    crate::backend::store::bump_state_revision_sqlx(&mut tx, tenant_id, StateDomain::Accounts)
        .await
        .map_err(AppError::Store)?;
    tx.commit().await.map_err(AppError::Db)?;
    service.runtime.notify_domain_events();
    Ok(account)
}

/// 命中既有账号时刷新展示身份，并在账号此前为可恢复异常态时自动恢复为 `Active`（`Disabled` 绝不越权改写）。
async fn refresh_identity(
    service: &AppService,
    mut account: Account,
    display_name: Option<&str>,
    avatar_url: Option<&str>,
) -> AppResult<Account> {
    let next_display = display_name
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let next_avatar = avatar_url
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let mut changed = false;
    if let Some(value) = next_display {
        if value != account.display_name {
            account.display_name = value;
            changed = true;
        }
    }
    if let Some(value) = next_avatar {
        if account.avatar_url.as_deref() != Some(value.as_str()) {
            account.avatar_url = Some(value);
            changed = true;
        }
    }
    if matches!(
        account.status,
        AccountStatus::NeedsReauth | AccountStatus::Error | AccountStatus::Expiring
    ) {
        account.status = AccountStatus::Active;
        account.last_error_code = None;
        account.last_error_message = None;
        changed = true;
    }
    if !changed {
        return Ok(account);
    }
    let now = Utc::now().to_rfc3339();
    if account.status == AccountStatus::Active {
        account.last_verified_at = Some(now.clone());
    }
    account.updated_at = now;
    let mut tx = crate::backend::store::begin_immediate(service.pool())
        .await
        .map_err(AppError::Store)?;
    crate::backend::store::update_account_sqlx_tx(&mut tx, service.tenant_id(), &account)
        .await
        .map_err(AppError::Store)?;
    crate::backend::store::bump_state_revision_sqlx(
        &mut tx,
        service.tenant_id(),
        StateDomain::Accounts,
    )
    .await
    .map_err(AppError::Store)?;
    tx.commit().await.map_err(AppError::Db)?;
    service.runtime.notify_domain_events();
    Ok(account)
}
