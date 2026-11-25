//! Application Service: Model Pricing Status, Catalog Queries & Mutations
//!
//! All mutations operate on the two converged local tables (`local_model_pricing` /
//! `local_model_bindings`). None of them trigger a historical cost recalculation:
//! the dashboard recomputes prices in memory at query time.

#[path = "conversation_pricing_lookup.rs"]
mod lookup;
#[path = "conversation_pricing_view.rs"]
mod view;

use crate::backend::application::prelude::*;
use crate::backend::application::{AppError, AppResult};
use crate::backend::domain::conversations::local_pricing::{normalize_raw_model, LocalPricingRow};
use crate::backend::domain::conversations::pricing::{
    canonical_base_model, cny_multiplier, PriceCatalog, DEFAULT_USD_TO_CNY_RATE,
};
use crate::backend::domain::conversations::usage::{
    ModelPriceEntryDto, ModelPricingCatalogDto, ModelPricingStatusDto,
};
use crate::backend::infrastructure::conversations::pricing_cache::PricingCache;
use crate::backend::infrastructure::conversations::pricing_fetcher::{
    fetch_tiered_pricing_catalog, fetch_usd_to_cny_rate, TieredFetchOutcome,
};
use crate::backend::infrastructure::tasks::{
    stages, ConflictPolicy, InfraError, PipelineDescriptor, TaskCapabilities, TaskHandle, TaskKind,
    TaskOutput, TaskSpec,
};
use crate::backend::store::conversations::local_model_binding_repo::{
    load_local_model_bindings_sqlx, revert_local_model_binding_to_auto_sqlx,
    upsert_local_model_binding_sqlx, LocalBindingAction,
};
use crate::backend::store::conversations::local_pricing_repo::{
    get_local_model_pricing_sqlx, load_local_model_pricing_sqlx, load_local_pricing_resolver_sqlx,
    set_local_model_price_locked_sqlx, upsert_local_override_price_sqlx, LocalOverridePrice,
};
use crate::backend::store::conversations::pricing_repo::{
    get_pricing_metadata_sqlx, load_usd_to_cny_rate_sqlx, set_pricing_metadata_sqlx,
};
use crate::backend::store::conversations::usage_turn_repo::load_distinct_usage_provider_models_sqlx;
use view::{build_local_pricing_entries, ActivePricingContext};

impl AppService {
    async fn load_active_pricing_context(&self) -> AppResult<ActivePricingContext> {
        let pool = self.db.pool();
        let tenant_id = self.tenant_id();

        let rate = load_usd_to_cny_rate_sqlx(pool, tenant_id)
            .await
            .unwrap_or(DEFAULT_USD_TO_CNY_RATE);
        let channel = get_pricing_metadata_sqlx(pool, tenant_id, "active_source_channel")
            .await
            .ok()
            .flatten()
            .unwrap_or_else(|| "bundled".to_string());
        let version = get_pricing_metadata_sqlx(pool, tenant_id, "catalog_version")
            .await
            .ok()
            .flatten()
            .unwrap_or_else(|| "bundled".to_string());
        let last_updated = get_pricing_metadata_sqlx(pool, tenant_id, "last_synced_at")
            .await
            .ok()
            .flatten()
            .unwrap_or_default();

        let local_rows: Vec<LocalPricingRow> = load_local_model_pricing_sqlx(pool, tenant_id)
            .await
            .unwrap_or_default()
            .into_iter()
            .map(LocalPricingRow::from)
            .collect();
        let resolver = load_local_pricing_resolver_sqlx(pool, tenant_id, rate).await?;
        // A ledger read failure must surface: silently substituting an empty ledger
        // would report every model as auto-matched and hide manual rebinds/ignores.
        let bindings = load_local_model_bindings_sqlx(pool, tenant_id).await?;

        Ok(ActivePricingContext {
            rate,
            channel,
            version,
            last_updated,
            resolver,
            local_rows,
            bindings,
        })
    }

    async fn build_pricing_status(&self) -> AppResult<ModelPricingStatusDto> {
        let ctx = self.load_active_pricing_context().await?;
        let distinct_local =
            load_distinct_usage_provider_models_sqlx(self.db.pool(), self.tenant_id())
                .await
                .unwrap_or_default();
        let local_entries = build_local_pricing_entries(&ctx, distinct_local);

        Ok(ModelPricingStatusDto {
            local_models_count: local_entries.len(),
            exchange_rate: ctx.rate,
            active_channel: ctx.channel,
            catalog_version: ctx.version,
            last_updated_at: ctx.last_updated,
        })
    }

    pub async fn get_model_pricing_status(&self) -> AppResult<ModelPricingStatusDto> {
        self.build_pricing_status().await
    }

    pub async fn get_model_pricing_catalog(&self) -> AppResult<ModelPricingCatalogDto> {
        let ctx = self.load_active_pricing_context().await?;
        let distinct_local =
            load_distinct_usage_provider_models_sqlx(self.db.pool(), self.tenant_id())
                .await
                .unwrap_or_default();
        let local_entries = build_local_pricing_entries(&ctx, distinct_local);

        Ok(ModelPricingCatalogDto {
            catalog_version: ctx.version,
            updated_at: ctx.last_updated,
            usd_to_cny_rate: ctx.rate,
            active_channel: ctx.channel,
            // The full-network reference catalog is never exposed as a payload;
            // the frontend operates on local used models only.
            local_models: local_entries,
        })
    }

    pub async fn set_model_pricing_exchange_rate(
        &self,
        rate: f64,
    ) -> AppResult<ModelPricingStatusDto> {
        if !(rate.is_finite() && rate > 0.0) {
            return Err(AppError::Validation("汇率必须为正数".to_string()));
        }
        set_pricing_metadata_sqlx(
            self.db.pool(),
            self.tenant_id(),
            "usd_to_cny_rate",
            &rate.to_string(),
        )
        .await?;
        self.build_pricing_status().await
    }

    pub async fn save_model_price_entry(
        &self,
        entry: ModelPriceEntryDto,
    ) -> AppResult<ModelPricingStatusDto> {
        let base_id = self
            .normalize_entry_base_id(&entry)
            .await?
            .ok_or_else(|| AppError::Validation("模型标识不能为空".to_string()))?;
        let currency = if entry.currency.trim().is_empty() {
            "CNY".to_string()
        } else {
            entry.currency.trim().to_string()
        };

        let price = LocalOverridePrice {
            currency,
            input_per_million: entry.input_per_million,
            cache_read_per_million: entry.cache_read_per_million,
            cache_write_per_million: entry.cache_write_per_million,
            reasoning_per_million: entry.reasoning_per_million,
            output_per_million: entry.output_per_million,
        };
        upsert_local_override_price_sqlx(self.db.pool(), self.tenant_id(), &base_id, &price)
            .await?;
        self.build_pricing_status().await
    }

    /// Rebinds a raw model to a base model id.
    ///
    /// The binding write is synchronous. Pricing an unknown base id may need network
    /// I/O, so it is delegated to a background Task Center pipeline; the new model's
    /// reference price may therefore land asynchronously.
    pub async fn rebind_model_pricing_alias(
        &self,
        raw_model: String,
        target_model_id: Option<String>,
    ) -> AppResult<ModelPricingStatusDto> {
        let fetcher = network_pricing_fetcher(self.db_path.clone());
        let (status, _) = self
            .rebind_model_pricing_alias_inner(raw_model, target_model_id, fetcher)
            .await?;
        Ok(status)
    }

    /// Test-only variant of [`rebind_model_pricing_alias`] that prices an unknown
    /// base id through an injected fetcher instead of the network. Returns the task
    /// handle so callers can await the asynchronous pricing result.
    #[cfg(test)]
    pub(crate) async fn rebind_model_pricing_alias_with_fetcher<Fetch>(
        &self,
        raw_model: String,
        target_model_id: Option<String>,
        fetcher: Fetch,
    ) -> AppResult<(ModelPricingStatusDto, Option<TaskHandle<usize>>)>
    where
        Fetch: FnOnce(f64) -> (f64, TieredFetchOutcome) + Send + 'static,
    {
        self.rebind_model_pricing_alias_inner(raw_model, target_model_id, fetcher)
            .await
    }

    async fn rebind_model_pricing_alias_inner<Fetch>(
        &self,
        raw_model: String,
        target_model_id: Option<String>,
        fetcher: Fetch,
    ) -> AppResult<(ModelPricingStatusDto, Option<TaskHandle<usize>>)>
    where
        Fetch: FnOnce(f64) -> (f64, TieredFetchOutcome) + Send + 'static,
    {
        let target = normalize_rebind_target(&raw_model, target_model_id.as_deref())?;
        let status = self.apply_rebind_binding(raw_model.trim(), target).await?;
        let handle = match target {
            Some(target_id) => {
                Some(self.spawn_rebind_pricing_task(target_id.to_string(), fetcher)?)
            }
            None => None,
        };
        Ok((status, handle))
    }

    fn rebind_pricing_pipeline() -> PipelineDescriptor {
        PipelineDescriptor::builder()
            .stage(stages::FETCH_PRICING, "查询本地缓存与远端报价")
            .stage(stages::PERSIST_CATALOG, "写入本地参考价")
            .build()
    }

    fn spawn_rebind_pricing_task<Fetch>(
        &self,
        target_id: String,
        fetcher: Fetch,
    ) -> AppResult<TaskHandle<usize>>
    where
        Fetch: FnOnce(f64) -> (f64, TieredFetchOutcome) + Send + 'static,
    {
        let tenant_id = self.tenant_id().to_string();
        let dedup_key = format!("{tenant_id}:model_pricing_rebind:{target_id}");
        // Deliberately not `ModelPricingSync`: this is a single-model on-demand lookup,
        // and the settings panel treats every ModelPricingSync task as a full catalog
        // sync whose result carries `ModelPricingSyncResultDto`.
        let spec = TaskSpec::new(TaskKind::Other, Some(dedup_key.clone()))
            .with_tenant_id(tenant_id)
            .with_title("按需补齐改绑模型价格")
            .with_user_visible(true)
            .with_capabilities(TaskCapabilities {
                cancellable: true,
                retryable: false,
                clearable: true,
            })
            .with_conflict_key(dedup_key)
            .with_conflict_policy(ConflictPolicy::Coalesce)
            .with_pipeline(Self::rebind_pricing_pipeline());

        let service = self.clone();
        self.spawn_pipeline_task(spec, move |cx| async move {
            let count = {
                let _fetch_stage = cx.enter_stage(stages::FETCH_PRICING);
                service
                    .ensure_target_priced_for_rebind(&target_id, fetcher)
                    .await
                    .map_err(InfraError::external)?
            };
            let _persist_stage = cx.enter_stage(stages::PERSIST_CATALOG);
            Ok(TaskOutput::with_summary(
                count,
                format!("改绑模型参考价已补齐：{count} 条"),
            ))
        })
    }

    async fn apply_rebind_binding(
        &self,
        raw_model: &str,
        target: Option<&str>,
    ) -> AppResult<ModelPricingStatusDto> {
        let pool = self.db.pool();
        let tenant_id = self.tenant_id();

        match target {
            Some(target_id) => {
                upsert_local_model_binding_sqlx(
                    pool,
                    tenant_id,
                    raw_model,
                    "",
                    LocalBindingAction::Rebind,
                    Some(target_id),
                )
                .await?;
            }
            None => {
                // "Cancel rebind" is a product action: keep the raw model in the
                // ledger as `auto` instead of deleting it, so it immediately resolves
                // back to its canonical base.
                revert_local_model_binding_to_auto_sqlx(
                    pool,
                    tenant_id,
                    raw_model,
                    "",
                    canonical_base_model(raw_model).as_deref(),
                )
                .await?;
            }
        }

        self.build_pricing_status().await
    }

    /// Base id a price write must land on.
    ///
    /// An explicit ledger `rebind` target wins; otherwise the canonical base derived
    /// from the raw model name; otherwise the legacy DTO hints. Display names such as
    /// `Gemini 4 Neon (High)` must never become a `local_model_pricing` key.
    async fn normalize_entry_base_id(
        &self,
        entry: &ModelPriceEntryDto,
    ) -> AppResult<Option<String>> {
        let raw_model = entry.raw_model.trim();
        if !raw_model.is_empty() {
            if let Some(target) = self.ledger_rebind_target(raw_model).await? {
                return Ok(Some(target));
            }
            if let Some(canonical) = canonical_base_model(raw_model) {
                return Ok(Some(canonical));
            }
        }
        Ok(entry_base_id(entry))
    }

    /// The ledger's explicit rebind target for one raw model spelling, if any.
    async fn ledger_rebind_target(&self, raw_model: &str) -> AppResult<Option<String>> {
        let norm = normalize_raw_model(raw_model);
        if norm.is_empty() {
            return Ok(None);
        }
        let bindings = load_local_model_bindings_sqlx(self.db.pool(), self.tenant_id()).await?;
        Ok(bindings
            .into_iter()
            .find(|binding| {
                binding.raw_model_norm == norm && binding.action == LocalBindingAction::Rebind
            })
            .and_then(|binding| binding.target_base_model_id)
            .map(|target| target.trim().to_string())
            .filter(|target| !target.is_empty()))
    }

    /// The lock flag always applies to a real pricing base, never to a display name:
    /// ledger rebind target → canonical base → existing `local_model_pricing` key.
    async fn normalize_lock_base_id(&self, model_id: &str) -> AppResult<String> {
        if let Some(target) = self.ledger_rebind_target(model_id).await? {
            return Ok(target);
        }
        let canonical = canonical_base_model(model_id);
        // Canonicalise *before* trusting an existing row: a legacy display-name row
        // (`Gemini 4 Neon (High)`) must never take the lock, or the canonical base the
        // dashboard reads would stay unlocked.
        if let Some(base) = canonical.as_deref() {
            if normalize_raw_model(base) != normalize_raw_model(model_id) {
                return Ok(base.to_string());
            }
        }
        if get_local_model_pricing_sqlx(self.db.pool(), self.tenant_id(), model_id)
            .await?
            .is_some()
        {
            return Ok(model_id.to_string());
        }
        Ok(canonical.unwrap_or_else(|| model_id.to_string()))
    }

    /// Reference price carried by any *other* spelling of `base_id`.
    ///
    /// A legacy display-name row (`Gemini 4 Neon (High)`) can be the only row holding a
    /// reference price. Locking the canonical base must reuse that price instead of
    /// failing, while still writing the lock onto the canonical key.
    async fn variant_reference_prices(
        &self,
        base_id: &str,
        rate: f64,
    ) -> AppResult<Option<LocalOverridePrice>> {
        let rows = load_local_model_pricing_sqlx(self.db.pool(), self.tenant_id()).await?;
        Ok(rows
            .iter()
            .filter(|row| row.base_model_id.trim() != base_id)
            .filter(|row| {
                canonical_base_model(&row.base_model_id).is_some_and(|canon| canon == base_id)
            })
            .find_map(|row| reference_prices_cny(row, rate)))
    }

    pub async fn set_model_pricing_lock(
        &self,
        model_id: String,
        locked: bool,
    ) -> AppResult<ModelPricingStatusDto> {
        let clean_id = model_id.trim().to_string();
        if clean_id.is_empty() {
            return Err(AppError::Validation("模型标识不能为空".to_string()));
        }
        let base_id = self.normalize_lock_base_id(&clean_id).await?;

        let pool = self.db.pool();
        let tenant_id = self.tenant_id();

        if !locked {
            set_local_model_price_locked_sqlx(pool, tenant_id, &base_id, false).await?;
            return self.build_pricing_status().await;
        }

        let existing = get_local_model_pricing_sqlx(pool, tenant_id, &base_id).await?;

        let has_override = existing.as_ref().is_some_and(|row| {
            row.override_input_per_million.is_some() || row.override_output_per_million.is_some()
        });

        if existing.is_some() && (has_override || existing.as_ref().is_some_and(|r| r.price_locked))
        {
            // Re-locking a row that already carries an override (or is already locked):
            // just flip the flag, keep the user's price snapshot.
            set_local_model_price_locked_sqlx(pool, tenant_id, &base_id, true).await?;
            return self.build_pricing_status().await;
        }

        let rate = load_usd_to_cny_rate_sqlx(pool, tenant_id)
            .await
            .unwrap_or(DEFAULT_USD_TO_CNY_RATE);
        let prices = match existing
            .as_ref()
            .and_then(|row| reference_prices_cny(row, rate))
        {
            Some(prices) => Some(prices),
            // 规范底座还没有行，但历史展示名变体可能带着用户看过的参考价：沿用它的价
            // 上锁，锁本身仍然落在规范底座上。
            None => self.variant_reference_prices(&base_id, rate).await?,
        }
        .or_else(|| bundled_prices_cny(&base_id, rate))
        .ok_or_else(|| AppError::NotFound(format!("未找到可上锁的模型价格: {base_id}")))?;

        upsert_local_override_price_sqlx(pool, tenant_id, &base_id, &prices).await?;
        self.build_pricing_status().await
    }

    pub async fn set_model_pricing_ignored(
        &self,
        raw_model: String,
        provider: Option<String>,
        ignored: bool,
    ) -> AppResult<ModelPricingStatusDto> {
        let trimmed_raw = raw_model.trim();
        if trimmed_raw.is_empty() {
            return Err(AppError::Validation("原始模型名称不能为空".to_string()));
        }

        let pool = self.db.pool();
        let tenant_id = self.tenant_id();

        if ignored {
            upsert_local_model_binding_sqlx(
                pool,
                tenant_id,
                trimmed_raw,
                provider.as_deref().unwrap_or(""),
                LocalBindingAction::Ignore,
                None,
            )
            .await?;
        } else {
            // "Cancel ignore" reverts to the ledger's default `auto` state instead of
            // deleting the row, so the raw model resolves again immediately.
            revert_local_model_binding_to_auto_sqlx(
                pool,
                tenant_id,
                trimmed_raw,
                provider.as_deref().unwrap_or(""),
                canonical_base_model(trimmed_raw).as_deref(),
            )
            .await?;
        }

        self.build_pricing_status().await
    }
}

fn normalize_rebind_target<'a>(
    raw_model: &str,
    target_model_id: Option<&'a str>,
) -> AppResult<Option<&'a str>> {
    if raw_model.trim().is_empty() {
        return Err(AppError::Validation("原始模型名称不能为空".to_string()));
    }
    Ok(target_model_id.map(str::trim).filter(|s| !s.is_empty()))
}

fn entry_base_id(entry: &ModelPriceEntryDto) -> Option<String> {
    entry
        .matched_model_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            entry
                .model_patterns
                .first()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
        })
        .or_else(|| {
            let raw = entry.raw_model.trim();
            (!raw.is_empty()).then_some(raw)
        })
        .map(|s| s.to_string())
}

fn reference_prices_cny(
    row: &crate::backend::store::conversations::local_pricing_repo::LocalModelPricing,
    rate: f64,
) -> Option<LocalOverridePrice> {
    let input = row.ref_raw_input_per_million.unwrap_or(0.0);
    let output = row.ref_raw_output_per_million.unwrap_or(0.0);
    if input <= 0.0 && output <= 0.0 {
        return None;
    }
    let multiplier = cny_multiplier(row.ref_raw_currency.as_deref(), rate);
    Some(LocalOverridePrice {
        currency: "CNY".to_string(),
        input_per_million: input * multiplier,
        cache_read_per_million: row.ref_raw_cache_read_per_million.unwrap_or(0.0) * multiplier,
        cache_write_per_million: row.ref_raw_cache_write_per_million.unwrap_or(0.0) * multiplier,
        reasoning_per_million: row.ref_raw_reasoning_per_million.unwrap_or(0.0) * multiplier,
        output_per_million: output * multiplier,
    })
}

fn bundled_prices_cny(base_id: &str, rate: f64) -> Option<LocalOverridePrice> {
    let bundled = PriceCatalog::bundled_with_rate(rate);
    let resolved = bundled.resolve_model("", base_id)?;
    let entry = resolved.entry;
    Some(LocalOverridePrice {
        currency: "CNY".to_string(),
        input_per_million: entry.input_per_million,
        cache_read_per_million: entry.cache_read_per_million,
        cache_write_per_million: entry.cache_write_per_million,
        reasoning_per_million: entry.reasoning_per_million,
        output_per_million: entry.output_per_million,
    })
}

/// The single production pricing fetcher: resolves the live rate (falling back to
/// the stored one), loads the on-disk reference catalog, then runs the tiered remote
/// chain. Shared by lazy pricing, rebind pricing and the explicit online sync.
pub(crate) fn network_pricing_fetcher(
    db_path: PathBuf,
) -> impl FnOnce(f64) -> (f64, TieredFetchOutcome) + Send + 'static {
    move |stored_rate| {
        let rate = fetch_usd_to_cny_rate().unwrap_or(stored_rate);
        let cache = PricingCache::for_db_path(&db_path).load();
        let outcome = fetch_tiered_pricing_catalog(rate, cache.entries.clone());
        (rate, outcome)
    }
}

#[cfg(test)]
#[path = "conversation_pricing_tests.rs"]
mod tests;
