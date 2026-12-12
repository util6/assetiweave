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
    /// 构造下发给伴侣的同步配置（不按扩展站点过滤）。
    pub async fn web_companion_sync_config(&self) -> AppResult<SyncConfig> {
        self.web_companion_sync_config_for_sites(None).await
    }

    /// 构造下发给伴侣的同步配置；若传入 `supported_sites`，`enabled_sites`
    /// 与 `cursors` 均严格收窄为「插件已启用 ∩ 伴侣声明支持」的站点集合。
    pub async fn web_companion_sync_config_for_sites(
        &self,
        supported_sites: Option<&[String]>,
    ) -> AppResult<SyncConfig> {
        let pool = self.pool();
        let tenant_id = self.tenant_id();
        let enablement = self.load_plugin_enablement().await?;
        let adapters =
            crate::backend::application::conversations::conversation_storage::list_adapters(
                pool, tenant_id,
            )
            .await
            .map_err(crate::backend::application::conversations::conversation_adapters::conversation_storage_error)?;

        let supported_filter: Option<BTreeSet<String>> = supported_sites.map(|sites| {
            sites
                .iter()
                .map(|site| site.trim().to_string())
                .filter(|site| !site.is_empty())
                .collect()
        });

        let enabled_sites: Vec<String> = adapters
            .iter()
            .filter(|adapter| is_web_record_adapter(Some(adapter), &adapter.id))
            .filter(|adapter| enablement.is_adapter_enabled(&adapter.id))
            .filter(|adapter| {
                supported_filter
                    .as_ref()
                    .is_none_or(|supported| supported.contains(&adapter.id))
            })
            .map(|adapter| adapter.id.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let enabled_set: BTreeSet<&str> = enabled_sites.iter().map(String::as_str).collect();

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
            if !enabled_set.contains(config.site_id.as_str()) {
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
            let enablement = self.load_plugin_enablement().await?;
            for item in discovered {
                let site_id = item.site_id.trim();
                if site_id.is_empty() || !enablement.is_adapter_enabled(site_id) {
                    continue;
                }
                resolve_or_create_companion_account(
                    self,
                    site_id,
                    &item.account_identifier,
                    item.display_name.as_deref(),
                    item.avatar_url.as_deref(),
                )
                .await?;
            }
        }
        let state = self.runtime.web_bridge_state();
        let immediate = matches!(request.poll_mode.as_deref(), Some("immediate"));
        if immediate {
            let sync_config = self
                .web_companion_sync_config_for_sites(Some(&request.supported_sites))
                .await?;
            let task = state.next_task(&request.inflight_task_ids);
            return Ok(Some(PollResponse { sync_config, task }));
        }

        let Some(task) = self
            .await_companion_task(&request.inflight_task_ids, POLL_WAIT_TIMEOUT)
            .await
        else {
            // `wait`：25 秒内始终没有任务 → HTTP 204 空闲。
            return Ok(None);
        };
        // 唤醒后再实时构造 `sync_config`，避免长轮询等待期间启停/账号状态变更导致陈旧配置。
        let sync_config = match self
            .web_companion_sync_config_for_sites(Some(&request.supported_sites))
            .await
        {
            Ok(config) => config,
            Err(error) => {
                // 任务已出队但配置构造失败：立即作废结算通道，让桌面端流水线秒级失败，
                // 而不是让它一直挂到 `SETTLEMENT_TIMEOUT`。
                self.runtime.web_bridge_state().cancel_task(&task.task_id);
                return Err(error);
            }
        };
        Ok(Some(PollResponse {
            sync_config,
            task: Some(task),
        }))
    }

    /// 长轮询：先**登记**通知再检查队列，避免丢唤醒。
    ///
    /// `Notify::notified()` 在首次被 poll 之前不会登记到等待者列表，而 `enqueue_task`
    /// 用的是 `notify_waiters()`（只唤醒已登记的等待者）。多线程 runtime 下，若任务恰好
    /// 在「创建 future」与「首次 poll」之间入队，这次唤醒会被丢弃，本轮长轮询将一直挂到
    /// 25 秒超时。窗口只有纳秒级、且超时会自愈（届时 `next_task` 仍能取到任务），所以这是
    /// 「让实现真正兑现注释里承诺的保证」而不是高危缺陷；`Notified::enable()` 正是为这种
    /// 「先登记、再查条件」的模式准备的。
    async fn await_companion_task(
        &self,
        inflight: &[String],
        timeout: Duration,
    ) -> Option<CompanionSyncTask> {
        let state = self.runtime.web_bridge_state();
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let notified = state.task_notifier().notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if let Some(task) = state.next_task(inflight) {
                return Some(task);
            }
            tokio::select! {
                _ = &mut notified => continue,
                _ = tokio::time::sleep_until(deadline) => {
                    return state.next_task(inflight);
                }
            }
        }
    }
}
