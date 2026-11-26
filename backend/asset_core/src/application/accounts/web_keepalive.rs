use super::dto::{AccountView, WebKeepaliveRunReport};
use super::params::{AccountListParams, WebAccountKeepaliveParams};
use crate::backend::application::{AppError, AppResult, AppService};
use crate::backend::domain::{AccountDomain, AccountStatus, DEFAULT_KEEP_ALIVE_INTERVAL_HOURS};
use crate::backend::infrastructure::runtime::AppRuntime;
use crate::backend::infrastructure::tasks::{
    stages, ConflictPolicy, PipelineDescriptor, TaskAdmission, TaskKind, TaskOutput, TaskSpec,
};
use crate::backend::store::{
    begin_immediate, load_web_sync_config_sqlx, update_web_sync_config_sqlx_tx,
};
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const KEEPALIVE_POLL_INTERVAL: Duration = Duration::from_secs(15 * 60);

impl AppService {
    pub async fn set_web_account_keepalive(
        &self,
        params: WebAccountKeepaliveParams,
    ) -> AppResult<AccountView> {
        let account = self.require_account(&params.account_id).await?;
        if !account.is_web() {
            return Err(AppError::Validation(
                "keepalive is only supported for web accounts".to_string(),
            ));
        }
        let mut config = load_web_sync_config_sqlx(self.db.pool(), self.tenant_id(), &account.id)
            .await
            .map_err(AppError::Store)?
            .ok_or_else(|| {
                AppError::NotFound(format!("web sync config not found: {}", account.id))
            })?;
        if let Some(hours) = params.interval_hours {
            if !(1..=720).contains(&hours) {
                return Err(AppError::Validation(
                    "keep_alive_interval_hours must be between 1 and 720".to_string(),
                ));
            }
            config.keep_alive_interval_hours = hours;
        } else if config.keep_alive_interval_hours <= 0 {
            config.keep_alive_interval_hours = DEFAULT_KEEP_ALIVE_INTERVAL_HOURS;
        }
        config.keep_alive_enabled = params.enabled;
        let mut tx = begin_immediate(self.db.pool())
            .await
            .map_err(AppError::Store)?;
        update_web_sync_config_sqlx_tx(&mut tx, self.tenant_id(), &config)
            .await
            .map_err(AppError::Store)?;
        tx.commit().await.map_err(AppError::Db)?;
        self.get_account(&account.id).await
    }

    pub async fn run_web_keepalive_pass_once(&self) -> AppResult<WebKeepaliveRunReport> {
        let global_enabled = self
            .backend_settings()
            .map(|s| s.web_account_keep_alive_enabled())
            .unwrap_or(false);
        let accounts = self
            .list_accounts(AccountListParams {
                domain: Some(AccountDomain::Web),
                ..Default::default()
            })
            .await?;

        let now = Utc::now();
        let due_accounts: Vec<String> = accounts
            .into_iter()
            .filter(|view| view.account.status != AccountStatus::Disabled)
            .filter(|view| {
                view.web_sync
                    .as_ref()
                    .is_some_and(|cfg| is_keepalive_due(&view.account, cfg, global_enabled, now))
            })
            .map(|view| view.account.id)
            .collect();

        if due_accounts.is_empty() {
            return Ok(WebKeepaliveRunReport::default());
        }

        let pipeline = PipelineDescriptor::builder()
            .stage(stages::KEEPALIVE, "静默保活校验")
            .stage(stages::PERSIST_CREDENTIALS, "刷新凭据与健康状态")
            .build();
        let spec = TaskSpec::global(
            TaskKind::WebAccountKeepalive,
            Some(format!("web-keepalive:{}", self.tenant_id())),
        )
        .with_tenant_id(self.tenant_id())
        .with_admission(TaskAdmission::Shadow)
        .with_conflict_policy(ConflictPolicy::Coalesce)
        .with_pipeline(pipeline);

        let service = self.clone();
        let handle = self.spawn_pipeline_task(spec, move |ctx| async move {
            let _keepalive_guard = ctx.enter_stage(stages::KEEPALIVE);
            let mut report = WebKeepaliveRunReport::default();
            for account_id in due_accounts {
                if ctx.is_cancelled() {
                    break;
                }
                report.checked_accounts += 1;
                let account = match service.require_account(&account_id).await {
                    Ok(acc) => acc,
                    Err(_) => {
                        report.failed_accounts += 1;
                        continue;
                    }
                };
                // 严格只走静默 whoami，绝不弹窗。
                match service
                    .verify_web_account_runtime(&account, Some(&ctx))
                    .await
                {
                    Ok(Some(res)) => {
                        if res.verified {
                            report.refreshed_accounts += 1;
                        } else if res.status == AccountStatus::NeedsReauth {
                            report.needs_reauth_accounts += 1;
                        } else {
                            report.failed_accounts += 1;
                        }
                    }
                    Ok(None) => {}
                    Err(_) => {
                        report.failed_accounts += 1;
                    }
                }
            }
            let _persist_guard = ctx.enter_stage(stages::PERSIST_CREDENTIALS);
            Ok(TaskOutput::with_summary(report, "网页账号后台保活完成"))
        })?;

        let snapshot = handle
            .wait_until_finished(self.runtime.task_runtime())
            .await;
        let report = snapshot
            .and_then(|snap| snap.result)
            .and_then(|val| serde_json::from_value::<WebKeepaliveRunReport>(val).ok())
            .unwrap_or_default();
        Ok(report)
    }
}

pub fn spawn_web_keepalive_scheduler(runtime: &Arc<AppRuntime>) {
    let Some(rt_handle) = runtime
        .task_runtime()
        .runtime_handle()
        .or_else(|| tokio::runtime::Handle::try_current().ok())
    else {
        return;
    };
    let cancellation = CancellationToken::new();
    let child_cancel = cancellation.clone();
    let weak_runtime = Arc::downgrade(runtime);

    let join = rt_handle.spawn(async move {
        let mut interval = tokio::time::interval(KEEPALIVE_POLL_INTERVAL);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        // 跳过启动当刻的首次瞬时 tick，等一个周期再巡检，避免抢占冷启动 I/O。
        interval.tick().await;
        loop {
            tokio::select! {
                _ = child_cancel.cancelled() => break,
                _ = interval.tick() => {
                    let Some(runtime) = weak_runtime.upgrade() else {
                        break;
                    };
                    let tenant_ids = crate::backend::store::load_all_tenant_ids_sqlx(runtime.db().pool())
                        .await
                        .unwrap_or_default();
                    for tenant_id in tenant_ids {
                        if child_cancel.is_cancelled() {
                            break;
                        }
                        let base = AppService::from_runtime(&runtime);
                        let service = if base.tenant_id() == tenant_id {
                            base
                        } else {
                            match base.for_tenant(&tenant_id).await {
                                Ok(svc) => svc,
                                Err(_) => continue,
                            }
                        };
                        if let Err(error) = service.run_web_keepalive_pass_once().await {
                            tracing::warn!(
                                action = "account.web_keepalive.pass_failed",
                                tenant_id = %tenant_id,
                                error = %error,
                                "web account keepalive pass failed"
                            );
                        }
                    }
                }
            }
        }
    });
    runtime.register_web_keepalive_coordinator(cancellation, join);
}

fn is_keepalive_due(
    account: &crate::backend::domain::Account,
    config: &crate::backend::domain::WebSyncAccountConfig,
    global_enabled: bool,
    now: DateTime<Utc>,
) -> bool {
    if !(config.keep_alive_enabled || global_enabled) {
        return false;
    }
    let interval_hours = config.keep_alive_interval_hours.max(1);
    let last_touch = account
        .last_verified_at
        .as_deref()
        .or(config.last_synced_at.as_deref());
    let Some(raw_ts) = last_touch else {
        return true;
    };
    let Ok(parsed) = DateTime::parse_from_rfc3339(raw_ts) else {
        return true;
    };
    now.signed_duration_since(parsed.with_timezone(&Utc)) >= ChronoDuration::hours(interval_hours)
}

#[cfg(test)]
#[path = "web_keepalive_tests.rs"]
mod tests;
