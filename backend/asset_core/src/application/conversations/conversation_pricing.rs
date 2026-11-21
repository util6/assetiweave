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
use crate::backend::domain::conversations::local_pricing::LocalPricingRow;
use crate::backend::domain::conversations::pricing::{PriceCatalog, DEFAULT_USD_TO_CNY_RATE};
use crate::backend::domain::conversations::usage::{
    ModelPriceEntryDto, ModelPricingCatalogDto, ModelPricingStatusDto,
};
use crate::backend::store::conversations::local_model_binding_repo::{
    delete_local_model_binding_sqlx, upsert_local_model_binding_sqlx, LocalBindingAction,
};
use crate::backend::store::conversations::local_pricing_repo::{
    load_local_model_pricing_sqlx, load_local_pricing_resolver_sqlx,
    set_local_model_price_locked_sqlx, upsert_local_override_price_sqlx, LocalOverridePrice,
};
use crate::backend::store::conversations::pricing_repo::{
    get_pricing_metadata_sqlx, load_usd_to_cny_rate_sqlx, set_pricing_metadata_sqlx,
};
use crate::backend::store::conversations::usage_repo::get_distinct_usage_provider_models_sqlx;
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

        Ok(ActivePricingContext {
            rate,
            channel,
            version,
            last_updated,
            resolver,
            local_rows,
        })
    }

    async fn build_pricing_status(&self) -> AppResult<ModelPricingStatusDto> {
        let ctx = self.load_active_pricing_context().await?;
        let distinct_local =
            get_distinct_usage_provider_models_sqlx(self.db.pool(), self.tenant_id())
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
            get_distinct_usage_provider_models_sqlx(self.db.pool(), self.tenant_id())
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
        let base_id = entry_base_id(&entry)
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

    pub async fn rebind_model_pricing_alias(
        &self,
        raw_model: String,
        target_model_id: Option<String>,
    ) -> AppResult<ModelPricingStatusDto> {
        let target = normalize_rebind_target(&raw_model, target_model_id.as_deref())?;
        if let Some(target_id) = target {
            self.ensure_target_priced_for_rebind(target_id).await?;
        }
        self.apply_rebind_binding(raw_model.trim(), target).await
    }

    /// Test-only variant of [`rebind_model_pricing_alias`] that prices an unknown
    /// base id through an injected fetcher instead of the network.
    #[cfg(test)]
    pub(crate) async fn rebind_model_pricing_alias_with_fetcher<Fetch>(
        &self,
        raw_model: String,
        target_model_id: Option<String>,
        fetcher: Fetch,
    ) -> AppResult<ModelPricingStatusDto>
    where
        Fetch: FnOnce(f64) -> (f64, crate::backend::infrastructure::conversations::pricing_fetcher::TieredFetchOutcome)
            + Send
            + 'static,
    {
        let target = normalize_rebind_target(&raw_model, target_model_id.as_deref())?;
        if let Some(target_id) = target {
            self.ensure_target_priced_for_rebind_with_fetcher(target_id, fetcher)
                .await?;
        }
        self.apply_rebind_binding(raw_model.trim(), target).await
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
                delete_local_model_binding_sqlx(pool, tenant_id, raw_model).await?;
            }
        }

        self.build_pricing_status().await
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

        let pool = self.db.pool();
        let tenant_id = self.tenant_id();

        if !locked {
            set_local_model_price_locked_sqlx(pool, tenant_id, &clean_id, false).await?;
            return self.build_pricing_status().await;
        }

        let existing =
            crate::backend::store::conversations::local_pricing_repo::get_local_model_pricing_sqlx(
                pool, tenant_id, &clean_id,
            )
            .await?;

        let has_override = existing.as_ref().is_some_and(|row| {
            row.override_input_per_million.is_some() || row.override_output_per_million.is_some()
        });

        if existing.is_some() && (has_override || existing.as_ref().is_some_and(|r| r.price_locked))
        {
            // Re-locking a row that already carries an override (or is already locked):
            // just flip the flag, keep the user's price snapshot.
            set_local_model_price_locked_sqlx(pool, tenant_id, &clean_id, true).await?;
            return self.build_pricing_status().await;
        }

        let rate = load_usd_to_cny_rate_sqlx(pool, tenant_id)
            .await
            .unwrap_or(DEFAULT_USD_TO_CNY_RATE);
        let prices = existing
            .as_ref()
            .and_then(|row| reference_prices_cny(row, rate))
            .or_else(|| bundled_prices_cny(&clean_id, rate))
            .ok_or_else(|| AppError::NotFound(format!("未找到可上锁的模型价格: {clean_id}")))?;

        upsert_local_override_price_sqlx(pool, tenant_id, &clean_id, &prices).await?;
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
            delete_local_model_binding_sqlx(pool, tenant_id, trimmed_raw).await?;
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
    Ok(target_model_id
        .map(str::trim)
        .filter(|s| !s.is_empty()))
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
    let multiplier = if row
        .ref_raw_currency
        .as_deref()
        .is_some_and(|c| c.eq_ignore_ascii_case("USD"))
    {
        rate
    } else {
        1.0
    };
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

#[cfg(test)]
#[path = "conversation_pricing_tests.rs"]
mod tests;
