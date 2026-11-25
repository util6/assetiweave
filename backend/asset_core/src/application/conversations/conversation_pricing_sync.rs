//! Application Service: Model Pricing Sync Pipeline
//!
//! Two-stage pipeline (ADR-0017): fetch the latest reference catalog + rate, then
//! persist it. The full remote catalog goes to the JSON cache file; only `ref_*`
//! columns of existing/used/rebound local bases are refreshed. User overrides and
//! the lock flag are never touched, and no historical recalculation runs.

use super::conversation_pricing_calibration::calibrate_pricing_ledger_sqlx;
use crate::backend::application::prelude::*;
use crate::backend::application::{AppError, AppResult};
use crate::backend::domain::conversations::local_pricing::{
    match_remote_reference, normalize_raw_model,
};
use crate::backend::domain::conversations::pricing::canonical_base_model;
use crate::backend::domain::conversations::usage::ModelPricingSyncResultDto;
use crate::backend::infrastructure::conversations::pricing_cache::{
    PricingCache, RemoteReferenceCatalog, PRICING_CACHE_SCHEMA_VERSION,
};
use crate::backend::infrastructure::conversations::pricing_fetcher::TieredFetchOutcome;
use crate::backend::infrastructure::tasks::{
    stages, ConflictPolicy, InfraError, PipelineDescriptor, TaskCapabilities, TaskHandle, TaskKind,
    TaskOutput, TaskSpec,
};
use crate::backend::store::conversations::local_model_binding_repo::{
    load_local_model_bindings_sqlx, LocalBindingAction,
};
use crate::backend::store::conversations::local_pricing_repo::{
    load_local_model_pricing_sqlx, upsert_local_ref_price_sqlx, LocalReferencePrice,
};
use crate::backend::store::conversations::pricing_repo::{
    get_pricing_metadata_sqlx, set_pricing_metadata_sqlx,
};
use chrono::Utc;
use std::collections::HashSet;
use tokio_util::sync::CancellationToken;

impl AppService {
    /// 价格同步流水线（阶段 id 全部来自 `stages::*` 编译期常量）。
    fn pricing_sync_pipeline() -> PipelineDescriptor {
        PipelineDescriptor::builder()
            .stage(stages::FETCH_PRICING, "获取最新价格与外汇汇率")
            .stage(stages::PERSIST_CATALOG, "更新报价缓存文件与本地参考价")
            .build()
    }

    /// 启动任务中心全量托管的在线价格同步任务。
    pub fn start_model_pricing_sync(
        &self,
        force: bool,
        target_models: Option<Vec<String>>,
    ) -> AppResult<TaskHandle<ModelPricingSyncResultDto>> {
        self.start_model_pricing_sync_with(
            force,
            target_models,
            super::conversation_pricing::network_pricing_fetcher(self.db_path.clone()),
        )
    }

    #[cfg(test)]
    pub(crate) fn start_model_pricing_sync_with_fetcher<Fetch>(
        &self,
        force: bool,
        fetcher: Fetch,
    ) -> AppResult<TaskHandle<ModelPricingSyncResultDto>>
    where
        Fetch: FnOnce(f64) -> (f64, TieredFetchOutcome) + Send + 'static,
    {
        self.start_model_pricing_sync_with(force, None, fetcher)
    }

    fn start_model_pricing_sync_with<Fetch>(
        &self,
        force: bool,
        target_models: Option<Vec<String>>,
        fetcher: Fetch,
    ) -> AppResult<TaskHandle<ModelPricingSyncResultDto>>
    where
        Fetch: FnOnce(f64) -> (f64, TieredFetchOutcome) + Send + 'static,
    {
        let tenant_id = self.tenant_id().to_string();
        let mut spec = TaskSpec::new(
            TaskKind::ModelPricingSync,
            Some(format!("{tenant_id}:model_pricing_sync")),
        )
        .with_tenant_id(tenant_id.clone())
        .with_title("模型价格同步")
        .with_capabilities(TaskCapabilities {
            cancellable: true,
            retryable: false,
            clearable: true,
        })
        .with_conflict_key(format!("{tenant_id}:model_pricing_sync"))
        .with_pipeline(Self::pricing_sync_pipeline());

        if force {
            spec = spec.with_conflict_policy(ConflictPolicy::CancelExisting);
        }

        let service = self.clone();
        self.spawn_pipeline_task(spec, move |cx| async move {
            let cancellation = cx.cancellation();
            let task_id = cx.task_id().to_string();
            let mut noop_progress = |_phase: &str, _message: &str| {};
            let result = service
                .run_pricing_sync_inner(
                    target_models,
                    Some(&cancellation),
                    Some(&task_id),
                    &mut noop_progress,
                    fetcher,
                )
                .await
                .map_err(InfraError::external)?;
            let mut summary = format!(
                "价格同步完成：渠道 {}，更新 {} 款模型参考价（汇率 {:.4}）",
                result.channel_used, result.models_count, result.exchange_rate
            );
            if let Some(reason) = result.warning.as_deref() {
                summary.push_str(&format!("；{reason}"));
            }
            Ok(TaskOutput::with_summary(result, summary))
        })
    }
}

impl AppService {
    async fn run_pricing_sync_inner<F, Fetch>(
        &self,
        target_models: Option<Vec<String>>,
        cancellation: Option<&CancellationToken>,
        task_id: Option<&str>,
        on_progress: &mut F,
        fetcher: Fetch,
    ) -> AppResult<ModelPricingSyncResultDto>
    where
        F: FnMut(&str, &str) + Send,
        Fetch: FnOnce(f64) -> (f64, TieredFetchOutcome) + Send + 'static,
    {
        if let Some(c) = cancellation {
            if c.is_cancelled() {
                return Err(AppError::Cancelled("模型价格同步已取消".to_string()));
            }
        }

        let pool = self.db.pool();
        let tenant_id = self.tenant_id();
        let task_runtime = self.runtime.task_runtime();

        if let Some(tid) = task_id {
            let already_declared = task_runtime
                .get(tid)
                .is_some_and(|snapshot| !snapshot.stages.is_empty());
            if !already_declared {
                let _ =
                    task_runtime.set_stages(tid, Self::pricing_sync_pipeline().to_initial_stages());
            }
        }

        let task_ctx = task_id.and_then(|tid| task_runtime.task_context(tid).ok());

        // Stage 1: fetch the fresh reference catalog + rate (cooldown ignored).
        on_progress("fetching", "正在获取最新模型价格及汇率...");
        let (channel, rate, catalog_version, entries, downgraded, warning) = {
            let stage_guard = task_ctx
                .as_ref()
                .map(|ctx| ctx.enter_stage(stages::FETCH_PRICING));
            // 同步前先幂等收敛台账：补齐观测到的 auto 行、重算 auto target、
            // 把非规范定价行折进底座。拉价前的台账是目标集合的唯一事实来源。
            let calibration = calibrate_pricing_ledger_sqlx(pool, tenant_id).await;
            if let Some(ref guard) = stage_guard {
                let message = match &calibration {
                    Ok(report) => format!(
                        "台账已校准：新增 {} 条 auto、重算 {} 条、收敛 {} 条底座行",
                        report.auto_inserted, report.auto_recomputed, report.pricing_rows_merged
                    ),
                    Err(error) => format!("台账校准失败（继续同步）：{error}"),
                };
                guard.record_step("calibrate_ledger", Some(message), None, None);
            }
            if let Err(error) = &calibration {
                tracing::warn!(
                    action = "pricing.ledger_calibration",
                    error = %error,
                    "pricing ledger calibration failed before fetch; continuing"
                );
            }
            if let Some(ref guard) = stage_guard {
                guard.record_step(
                    "fetch_rate",
                    Some("正在获取 USD/CNY 实时外汇汇率".to_string()),
                    None,
                    None,
                );
            }

            let cached_rate = get_pricing_metadata_sqlx(pool, tenant_id, "usd_to_cny_rate")
                .await
                .ok()
                .flatten()
                .and_then(|s| s.parse::<f64>().ok())
                .unwrap_or(crate::backend::domain::conversations::pricing::DEFAULT_USD_TO_CNY_RATE);

            if let Some(c) = cancellation {
                if c.is_cancelled() {
                    return Err(AppError::Cancelled("模型价格同步已取消".to_string()));
                }
            }

            let (live_rate, outcome) = tokio::task::spawn_blocking(move || fetcher(cached_rate))
                .await
                .map_err(|e| AppError::external(format!("定价拉取失败: {e}")))?;

            if let Some(ref guard) = stage_guard {
                guard.record_step(
                    "rate_done",
                    Some(format!("参考汇率: 1 USD = ¥{live_rate:.4}")),
                    None,
                    None,
                );
                let mut message = format!(
                    "按需获取完成: 渠道 [{}] 共 {} 条参考报价",
                    outcome.channel.as_str(),
                    outcome.entries.len()
                );
                if let Some(reason) = outcome.warning.as_deref() {
                    message.push_str(&format!("；{reason}"));
                }
                guard.record_step("fetch_done", Some(message), None, None);
            }

            (
                outcome.channel,
                live_rate,
                outcome.catalog_version,
                outcome.entries,
                outcome.downgraded,
                outcome.warning,
            )
        };

        // Stage 2: persist the JSON cache and refresh only `ref_*` columns.
        on_progress("persisting", "正在更新报价缓存与本地参考价...");
        let (synced_models_count, now) = {
            let stage_guard = task_ctx
                .as_ref()
                .map(|ctx| ctx.enter_stage(stages::PERSIST_CATALOG));
            if let Some(ref guard) = stage_guard {
                guard.record_step(
                    "persist_cache",
                    Some("正在原子写入远端报价缓存文件".to_string()),
                    None,
                    None,
                );
            }

            if let Some(c) = cancellation {
                if c.is_cancelled() {
                    return Err(AppError::Cancelled("模型价格同步已取消".to_string()));
                }
            }

            let now = Utc::now().to_rfc3339();
            let channel_str = channel.as_str().to_string();
            let cache = PricingCache::for_db_path(&self.db_path);

            if downgraded {
                // Failed attempt: advance the cooldown timestamp while keeping the
                // previously cached entries, and never stamp `ref_synced_at` /
                // `last_synced_at` with data that was not freshly fetched.
                let previous = cache.load();
                let catalog = RemoteReferenceCatalog {
                    schema_version: PRICING_CACHE_SCHEMA_VERSION,
                    channel: if previous.channel.trim().is_empty() {
                        channel_str.clone()
                    } else {
                        previous.channel.clone()
                    },
                    catalog_version: if previous.catalog_version.trim().is_empty() {
                        catalog_version.clone()
                    } else {
                        previous.catalog_version.clone()
                    },
                    fetched_at: now.clone(),
                    entries: previous.entries.clone(),
                };
                if let Err(error) = cache.save_atomic(&catalog) {
                    tracing::warn!("failed to record pricing attempt: {error}");
                }
                if let Some(ref guard) = stage_guard {
                    guard.record_step(
                        "persist_skipped",
                        Some("远端渠道不可达，未更新本地参考价与同步时间".to_string()),
                        None,
                        None,
                    );
                }
                (0usize, now)
            } else {
                let catalog = RemoteReferenceCatalog {
                    schema_version: PRICING_CACHE_SCHEMA_VERSION,
                    channel: channel_str.clone(),
                    catalog_version: catalog_version.clone(),
                    fetched_at: now.clone(),
                    entries: entries.clone(),
                };
                if let Err(error) = cache.save_atomic(&catalog) {
                    tracing::warn!("failed to write pricing cache: {error}");
                }

                // Refresh only existing local bases ∪ rebind targets ∪ currently used models.
                let targets = collect_refresh_targets(pool, tenant_id, target_models).await;

                let mut written: HashSet<String> = HashSet::new();
                let mut count = 0usize;
                for (provider, model) in targets {
                    if let Some((remote_base, entry)) =
                        match_remote_reference(&entries, &provider, &model)
                    {
                        // 远端键可能带日期版本戳；落库键必须再收敛一次到底座。
                        let Some(base) = canonical_base_model(&remote_base) else {
                            continue;
                        };
                        let key = base.to_ascii_lowercase();
                        if !written.insert(key) {
                            continue;
                        }
                        let price = LocalReferencePrice {
                            provider: entry.provider.clone(),
                            source_channel: Some(channel_str.clone()),
                            raw_currency: Some(entry.raw_currency.clone()),
                            input_per_million: Some(entry.raw_input_per_million),
                            cache_read_per_million: Some(entry.raw_cache_read_per_million),
                            cache_write_per_million: Some(entry.raw_cache_write_per_million),
                            reasoning_per_million: Some(entry.raw_reasoning_per_million),
                            output_per_million: Some(entry.raw_output_per_million),
                            synced_at: Some(now.clone()),
                        };
                        upsert_local_ref_price_sqlx(pool, tenant_id, &base, &price).await?;
                        count += 1;
                    }
                }

                set_pricing_metadata_sqlx(pool, tenant_id, "usd_to_cny_rate", &rate.to_string())
                    .await?;
                set_pricing_metadata_sqlx(pool, tenant_id, "catalog_version", &catalog_version)
                    .await?;
                set_pricing_metadata_sqlx(pool, tenant_id, "active_source_channel", &channel_str)
                    .await?;
                set_pricing_metadata_sqlx(pool, tenant_id, "last_synced_at", &now).await?;

                if let Some(ref guard) = stage_guard {
                    guard.record_step(
                        "persist_done",
                        Some(format!("本地参考价已更新: {count} 款模型")),
                        None,
                        None,
                    );
                }
                (count, now)
            }
        };

        on_progress("completed", "模型价格同步已完成");

        Ok(ModelPricingSyncResultDto {
            channel_used: channel.as_str().to_string(),
            models_count: synced_models_count,
            exchange_rate: rate,
            catalog_version,
            updated_at: now,
            downgraded,
            warning,
        })
    }
}

/// Ledger-driven union of refresh candidates, each resolved to its canonical base.
///
/// Candidates are: existing `local_model_pricing` bases, ledger rows with
/// `action != ignore` and a non-empty target, and explicitly requested models.
/// Every candidate is resolved with "ledger rebind target first → canonical base →
/// drop", then deduplicated by the resulting base. Dirty text and ignored raw
/// models therefore can never leak into `local_model_pricing`, and an explicit
/// model is canonicalised just like everything else.
async fn collect_refresh_targets(
    pool: &sqlx::SqlitePool,
    tenant_id: &str,
    explicit: Option<Vec<String>>,
) -> Vec<(String, String)> {
    let bindings = load_local_model_bindings_sqlx(pool, tenant_id)
        .await
        .unwrap_or_default();
    let ignore_set: HashSet<String> = bindings
        .iter()
        .filter(|binding| binding.action == LocalBindingAction::Ignore)
        .map(|binding| normalize_raw_model(&binding.raw_model_norm))
        .collect();
    let rebind_targets: std::collections::HashMap<String, String> = bindings
        .iter()
        .filter(|binding| binding.action == LocalBindingAction::Rebind)
        .filter_map(|binding| {
            let target = binding.target_base_model_id.as_deref()?.trim();
            (!target.is_empty()).then(|| {
                (
                    normalize_raw_model(&binding.raw_model_norm),
                    target.to_string(),
                )
            })
        })
        .collect();

    let mut targets: Vec<(String, String)> = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |provider: String, model: String| {
        let trimmed = model.trim();
        if trimmed.is_empty() {
            return;
        }
        let norm = normalize_raw_model(trimmed);
        if ignore_set.contains(&norm) {
            return;
        }
        // A user rebind wins verbatim; otherwise fold the raw name into its base.
        let base = match rebind_targets.get(&norm) {
            Some(target) => target.clone(),
            None => match canonical_base_model(trimmed) {
                Some(base) => base,
                None => return,
            },
        };
        let base = base.trim().to_string();
        if base.is_empty() {
            return;
        }
        let key = format!(
            "{}::{}",
            provider.to_ascii_lowercase(),
            base.to_ascii_lowercase()
        );
        if seen.insert(key) {
            targets.push((provider, base));
        }
    };

    if let Some(models) = explicit {
        for model in models {
            push(String::new(), model);
        }
        return targets;
    }

    for row in load_local_model_pricing_sqlx(pool, tenant_id)
        .await
        .unwrap_or_default()
    {
        push(row.provider, row.base_model_id);
    }
    for binding in &bindings {
        if binding.action == LocalBindingAction::Ignore {
            continue;
        }
        match binding.target_base_model_id.as_deref().map(str::trim) {
            Some(target) if !target.is_empty() => {}
            _ => continue,
        }
        // Resolve through the raw name so `rebind` keeps its verbatim target.
        push(binding.provider.clone(), binding.raw_model.clone());
    }

    targets
}

#[cfg(test)]
#[path = "conversation_pricing_sync_tests.rs"]
mod tests;
