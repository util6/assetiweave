//! 一次性历史账本 / 定价底座幂等收敛（#254 T4）。
//!
//! 启动时有界执行一次，顺序固定：补齐观测到的 `auto` 绑定、重算 `auto` 行的
//! 派生 target、把脏文本 / 别名定价行合并到 `canonical_base_model` 底座。全部是
//! 本机 SQLite 小表读写，不发网络请求、不扫目录；完成后由
//! `model_pricing_metadata` 标记短路，因此不属于 ADR-0017 关注的长任务
//! （>1s 的目录扫描 / 网络拉取）。

use std::collections::BTreeMap;

use sqlx::SqlitePool;

use crate::backend::domain::conversations::pricing::canonical_base_model;
use crate::backend::store::conversations::local_model_binding_repo::{
    load_local_model_bindings_sqlx, upsert_auto_bindings_sqlx, AutoBindingInput,
    AutoBindingWriteMode, LocalBindingAction,
};
use crate::backend::store::conversations::local_pricing_repo::{
    delete_local_model_pricing_sqlx, load_local_model_pricing_sqlx,
    upsert_local_override_price_sqlx, upsert_local_ref_price_sqlx, LocalModelPricing,
    LocalOverridePrice, LocalReferencePrice,
};
use crate::backend::store::conversations::pricing_repo::{
    get_pricing_metadata_sqlx, set_pricing_metadata_sqlx,
};
use crate::backend::store::conversations::usage_turn_repo::load_distinct_usage_provider_models_sqlx;
use crate::backend::store::StoreResult;

/// Metadata key recording that the one-shot calibration already ran for a tenant.
pub(crate) const LEDGER_CALIBRATED_METADATA_KEY: &str = "model_binding_ledger_calibrated_v1";

/// What one calibration pass actually changed. Every counter is zero on a second
/// pass, which is what makes the pass strictly idempotent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct LedgerCalibrationReport {
    pub auto_inserted: usize,
    pub auto_recomputed: usize,
    pub pricing_rows_merged: usize,
}

/// A reference price only counts when it can price a request. Rows carrying merely
/// metadata (channel / currency / timestamp) are still "no reference".
fn has_valid_reference(row: &LocalModelPricing) -> bool {
    row.ref_raw_input_per_million.unwrap_or(0.0) > 0.0
        || row.ref_raw_output_per_million.unwrap_or(0.0) > 0.0
}

/// In-memory view of the canonical row being merged into. Kept separate from the
/// full row so multiple old rows converging on one base follow "first come, first
/// kept" without re-reading the table between writes.
#[derive(Debug, Clone)]
struct CanonState {
    provider: String,
    has_reference: bool,
    locked: bool,
}

/// Runs the full idempotent calibration for one tenant.
///
/// 1. Insert an `auto` ledger row for every observed `(provider, model)` pair that
///    has no ledger entry yet. Dirty raw names are still recorded with a `NULL`
///    target — "observed but not mergeable" must stay distinguishable from "never
///    seen".
/// 2. Recompute the target of existing `auto` rows from their raw name. Only rows
///    whose target actually changes are written, so a second pass is a no-op. The
///    store SQL guard keeps `rebind` / `ignore` rows untouchable.
/// 3. Fold every non-canonical `local_model_pricing` key into its canonical base:
///    the base keeps its own reference price and lock; a missing reference price or
///    lock is inherited from the old row, then the old row is deleted.
pub(crate) async fn calibrate_pricing_ledger_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
) -> StoreResult<LedgerCalibrationReport> {
    let mut report = LedgerCalibrationReport::default();

    let observed = load_distinct_usage_provider_models_sqlx(pool, tenant_id).await?;
    let missing_inputs: Vec<AutoBindingInput> = observed
        .into_iter()
        .map(|item| AutoBindingInput {
            raw_model: item.model.clone(),
            provider: item.provider,
            target_base_model_id: canonical_base_model(&item.model),
        })
        .collect();
    report.auto_inserted = upsert_auto_bindings_sqlx(
        pool,
        tenant_id,
        &missing_inputs,
        AutoBindingWriteMode::InsertMissingOnly,
    )
    .await?;

    let bindings = load_local_model_bindings_sqlx(pool, tenant_id).await?;
    let mut changed_inputs = Vec::new();
    for binding in bindings
        .iter()
        .filter(|binding| binding.action == LocalBindingAction::Auto)
    {
        let target = canonical_base_model(&binding.raw_model);
        let current = binding
            .target_base_model_id
            .as_deref()
            .map(str::trim)
            .filter(|target| !target.is_empty());
        if current == target.as_deref() {
            continue;
        }
        changed_inputs.push(AutoBindingInput {
            raw_model: binding.raw_model.clone(),
            provider: binding.provider.clone(),
            target_base_model_id: target,
        });
    }
    report.auto_recomputed = upsert_auto_bindings_sqlx(
        pool,
        tenant_id,
        &changed_inputs,
        AutoBindingWriteMode::RecomputeAutoOnly,
    )
    .await?;

    report.pricing_rows_merged = converge_pricing_rows_sqlx(pool, tenant_id).await?;
    Ok(report)
}

/// Folds duplicate / dirty pricing keys into their canonical base.
///
/// Merge priority is deterministic: rows are visited in `base_model_id` order, so
/// when several old rows compete for one base the lexicographically smallest row
/// wins the reference price, the lock, and the provider fallback.
async fn converge_pricing_rows_sqlx(pool: &SqlitePool, tenant_id: &str) -> StoreResult<usize> {
    let rows = load_local_model_pricing_sqlx(pool, tenant_id).await?;
    let mut states: BTreeMap<String, CanonState> = rows
        .iter()
        .map(|row| {
            (
                row.base_model_id.trim().to_ascii_lowercase(),
                CanonState {
                    provider: row.provider.clone(),
                    has_reference: has_valid_reference(row),
                    locked: row.price_locked,
                },
            )
        })
        .collect();

    let mut merged = 0usize;
    for row in &rows {
        let Some(canon) = canonical_base_model(&row.base_model_id) else {
            // Dirty text stays untouched: never merged, never deleted.
            continue;
        };
        let old_key = row.base_model_id.trim().to_ascii_lowercase();
        if canon == old_key {
            continue;
        }

        let state = states.get(&canon).cloned().unwrap_or_else(|| CanonState {
            provider: String::new(),
            has_reference: false,
            locked: false,
        });

        let inherited_provider = if state.provider.trim().is_empty() {
            row.provider.clone()
        } else {
            state.provider.clone()
        };
        let ref_to_write =
            (!state.has_reference && has_valid_reference(row)).then(|| LocalReferencePrice {
                provider: inherited_provider.clone(),
                source_channel: row.ref_source_channel.clone(),
                raw_currency: row.ref_raw_currency.clone(),
                input_per_million: row.ref_raw_input_per_million,
                cache_read_per_million: row.ref_raw_cache_read_per_million,
                cache_write_per_million: row.ref_raw_cache_write_per_million,
                reasoning_per_million: row.ref_raw_reasoning_per_million,
                output_per_million: row.ref_raw_output_per_million,
                synced_at: row.ref_synced_at.clone(),
            });
        let override_to_write = (row.price_locked && !state.locked).then(|| LocalOverridePrice {
            currency: row
                .override_currency
                .clone()
                .map(|currency| currency.trim().to_string())
                .filter(|currency| !currency.is_empty())
                .unwrap_or_else(|| "CNY".to_string()),
            input_per_million: row.override_input_per_million.unwrap_or(0.0),
            cache_read_per_million: row.override_cache_read_per_million.unwrap_or(0.0),
            cache_write_per_million: row.override_cache_write_per_million.unwrap_or(0.0),
            reasoning_per_million: row.override_reasoning_per_million.unwrap_or(0.0),
            output_per_million: row.override_output_per_million.unwrap_or(0.0),
        });

        if let Some(price) = ref_to_write.as_ref() {
            upsert_local_ref_price_sqlx(pool, tenant_id, &canon, price).await?;
        }
        if let Some(price) = override_to_write.as_ref() {
            upsert_local_override_price_sqlx(pool, tenant_id, &canon, price).await?;
        }
        if delete_local_model_pricing_sqlx(pool, tenant_id, &row.base_model_id).await? {
            merged += 1;
        }

        states.remove(&old_key);
        states.insert(
            canon,
            CanonState {
                provider: inherited_provider,
                has_reference: state.has_reference || ref_to_write.is_some(),
                locked: state.locked || override_to_write.is_some(),
            },
        );
    }
    Ok(merged)
}

/// Runs [`calibrate_pricing_ledger_sqlx`] at most once per tenant.
///
/// Returns `true` only for the pass that actually ran. The metadata marker is
/// written after a successful pass, so a crash mid-pass retries on the next start
/// instead of leaving a half-calibrated ledger marked as done.
pub(crate) async fn ensure_pricing_ledger_calibrated_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
) -> StoreResult<bool> {
    if get_pricing_metadata_sqlx(pool, tenant_id, LEDGER_CALIBRATED_METADATA_KEY)
        .await?
        .is_some()
    {
        return Ok(false);
    }
    calibrate_pricing_ledger_sqlx(pool, tenant_id).await?;
    set_pricing_metadata_sqlx(pool, tenant_id, LEDGER_CALIBRATED_METADATA_KEY, "1").await?;
    Ok(true)
}
