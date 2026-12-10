//! `/v1/ext/poll` 的同步配置下发与长轮询调度（#410）。
//!
//! `enabled_sites` 只含 `plugin_enablements` 已声明启用的网页对话适配器；
//! `disabled_accounts` 覆盖 `accounts.status == Disabled`；`cursors` 来自
//! `conversation_streams.config_json.web_sync_cursor`（网页增量游标的唯一真相源）。

use super::accounts::resolve_or_create_companion_account;
use super::protocol::{CursorRef, DisabledAccountRef, PollRequest, PollResponse, SyncConfig};
use crate::backend::application::conversations::conversation_sync_support::is_web_record_adapter;
use crate::backend::application::{AppError, AppResult, AppService};
use crate::backend::domain::{AccountDomain, AccountListFilter, AccountStatus};
use crate::backend::infrastructure::web_bridge::CompanionSyncTask;
use std::collections::BTreeSet;
use std::time::Duration;

/// `wait` 模式无任务时的最长挂起时间。
pub const POLL_WAIT_TIMEOUT: Duration = Duration::from_secs(25);

impl AppService {
    /// 构造下发给伴侣的同步配置。
    pub async fn web_companion_sync_config(&self) -> AppResult<SyncConfig> {
        let pool = self.pool();
        let tenant_id = self.tenant_id();
        let enablement = self.load_plugin_enablement().await?;
        let adapters =
            crate::backend::application::conversations::conversation_storage::list_adapters(
                pool, tenant_id,
            )
            .await
            .map_err(crate::backend::application::conversations::conversation_adapters::conversation_storage_error)?;

        let enabled_sites: Vec<String> = adapters
            .iter()
            .filter(|adapter| is_web_record_adapter(Some(adapter), &adapter.id))
            .filter(|adapter| enablement.is_adapter_enabled(&adapter.id))
            .map(|adapter| adapter.id.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();

        let accounts = crate::backend::store::list_accounts_sqlx(
            pool,
            tenant_id,
            &AccountListFilter {
                domain: Some(AccountDomain::Web),
                ..Default::default()
            },
        )
        .await
        .map_err(AppError::Store)?;
        let configs = crate::backend::store::list_web_sync_configs_sqlx(pool, tenant_id)
            .await
            .map_err(AppError::Store)?;

        let mut disabled_accounts = Vec::new();
        let mut cursors = Vec::new();
        for config in &configs {
            let Some(account) = accounts.iter().find(|item| item.id == config.account_id) else {
                continue;
            };
            let Some(identifier) = account.account_identifier.as_deref() else {
                continue;
            };
            if account.status == AccountStatus::Disabled {
                disabled_accounts.push(DisabledAccountRef {
                    site_id: config.site_id.clone(),
                    account_identifier: identifier.to_string(),
                });
                continue;
            }
            let source =
                crate::backend::application::conversations::conversation_streams::load_source(
                    pool,
                    tenant_id,
                    &config.source_id,
                )
                .await?;
            let cursor = source.as_ref().and_then(super::ingest::companion_cursor);
            cursors.push(CursorRef {
                site_id: config.site_id.clone(),
                account_identifier: identifier.to_string(),
                cursor,
            });
        }

        Ok(SyncConfig {
            enabled_sites,
            disabled_accounts,
            cursors,
        })
    }

    /// 处理一次 `/v1/ext/poll`。`Ok(None)` 表示长轮询超时，路由层返回 HTTP 204。
    pub async fn poll_web_companion(
        &self,
        request: &PollRequest,
    ) -> AppResult<Option<PollResponse>> {
        if let Some(discovered) = request.discovered_accounts.as_deref() {
            for item in discovered {
                resolve_or_create_companion_account(
                    self,
                    &item.site_id,
                    &item.account_identifier,
                    item.display_name.as_deref(),
                    item.avatar_url.as_deref(),
                )
                .await?;
            }
        }
        let sync_config = self.web_companion_sync_config().await?;
        let state = self.runtime.web_bridge_state();
        let immediate = matches!(request.poll_mode.as_deref(), Some("immediate"));
        let task = if immediate {
            state.next_task(&request.inflight_task_ids)
        } else {
            self.await_companion_task(&request.inflight_task_ids, POLL_WAIT_TIMEOUT)
                .await
        };
        match task {
            Some(task) => Ok(Some(PollResponse {
                sync_config,
                task: Some(task),
            })),
            // `immediate`：立即返回 200，任务允许为 null。
            None if immediate => Ok(Some(PollResponse {
                sync_config,
                task: None,
            })),
            // `wait`：25 秒内始终没有任务 → HTTP 204 空闲。
            None => Ok(None),
        }
    }

    /// 长轮询：先注册通知再检查队列，避免丢唤醒。
    async fn await_companion_task(
        &self,
        inflight: &[String],
        timeout: Duration,
    ) -> Option<CompanionSyncTask> {
        let state = self.runtime.web_bridge_state();
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let notified = state.task_notifier().notified();
            if let Some(task) = state.next_task(inflight) {
                return Some(task);
            }
            tokio::select! {
                _ = notified => continue,
                _ = tokio::time::sleep_until(deadline) => {
                    return state.next_task(inflight);
                }
            }
        }
    }
}
