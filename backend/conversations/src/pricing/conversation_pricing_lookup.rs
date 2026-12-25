//! Lazy, per-need pricing of unknown models' API track.
//!
//! Lookup order is fixed: bundled seed → `local_model_pricing` (`api_raw_*`) → JSON cache →
//! remote API only when the cache is outside its cooldown. Each hit writes at most
//! one canonical `local_model_pricing` API row and never touches `custom_*`.

use super::*;
use crate::pricing::local_pricing::{match_remote_reference, normalize_raw_model};
use crate::pricing::local_pricing_repo::{
    load_local_model_pricing_sqlx, load_local_pricing_resolver_sqlx, upsert_local_api_price_sqlx,
    LocalApiPrice, LocalModelPricing,
};
use crate::pricing::pricing::{
    canonical_base_model, is_dirty_model_name, normalize_model_name, PriceCatalog,
    RemoteReferenceEntry,
};
use crate::pricing::pricing_cache::{PricingCache, PRICING_CACHE_COOLDOWN_SECS};
use crate::pricing::pricing_fetcher::TieredFetchOutcome;
use crate::pricing::pricing_source::PricingCatalogSource;
use crate::service::ConversationsService;
use chrono::{Duration, Utc};
use std::collections::HashSet;

impl ConversationsService {
    /// Production entry point: prices unknown models, allowing a real remote fetch
    /// once the JSON cache cooldown has elapsed.
    pub(crate) async fn ensure_models_priced(
        &self,
        targets: &[(String, String)],
    ) -> AppResult<usize> {
        let source = self.resolve_pricing_catalog_source().await?;
        let fetcher =
            super::network_pricing_fetcher(self.kernel.db_path().to_path_buf(), source.clone());
        self.ensure_models_priced_inner(targets, false, source, fetcher)
            .await
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn ensure_models_priced_with_fetcher<Fetch>(
        &self,
        targets: &[(String, String)],
        fetcher: Fetch,
    ) -> AppResult<usize>
    where
        Fetch: FnOnce(f64) -> (f64, TieredFetchOutcome) + Send + 'static,
    {
        self.ensure_models_priced_inner(targets, false, PricingCatalogSource::default(), fetcher)
            .await
    }

    /// Rebinding to an arbitrary base id: always materialise a local row (even an
    /// empty reference) so the user can price it manually later.
    pub(super) async fn ensure_target_priced_for_rebind<Fetch>(
        &self,
        target_id: &str,
        source: PricingCatalogSource,
        fetcher: Fetch,
    ) -> AppResult<usize>
    where
        Fetch: FnOnce(f64) -> (f64, TieredFetchOutcome) + Send + 'static,
    {
        self.ensure_models_priced_inner(
            &[(String::new(), target_id.to_string())],
            true,
            source,
            fetcher,
        )
        .await
    }

    pub(super) async fn ensure_models_priced_inner<Fetch>(
        &self,
        targets: &[(String, String)],
        create_empty: bool,
        source: PricingCatalogSource,
        fetcher: Fetch,
    ) -> AppResult<usize>
    where
        Fetch: FnOnce(f64) -> (f64, TieredFetchOutcome) + Send + 'static,
    {
        if targets.is_empty() {
            return Ok(0);
        }
        let pool = self.kernel.pool();
        let rate = load_usd_to_cny_rate_sqlx(pool)
            .await
            .unwrap_or(DEFAULT_USD_TO_CNY_RATE);

        let local_rows = load_local_model_pricing_sqlx(pool)
            .await
            .unwrap_or_default();
        let resolver = load_local_pricing_resolver_sqlx(pool, rate).await?;
        let bundled = PriceCatalog::bundled_with_rate(rate);

        let mut pending: Vec<(String, String)> = Vec::new();
        let mut seen = HashSet::new();
        for (provider, model) in targets {
            let trimmed = model.trim();
            if trimmed.is_empty() || is_dirty_model_name(trimmed) {
                continue;
            }
            if resolver.is_ignored(trimmed) {
                continue;
            }
            // Single source of truth: identity merge (exact rebind + canonical rebind inheritance).
            let Some(base) = resolver.resolve_base_model_id(trimmed) else {
                continue;
            };
            // Only skip when an API price already exists; having a custom price must never
            // block fetching the API track for side-by-side comparison.
            if row_has_api_price(&local_rows, &base) {
                continue;
            }
            if bundled.resolve_model(provider, &base).is_some() {
                continue;
            }
            let key = normalize_model_name(&base);
            if key.is_empty() {
                continue;
            }
            if seen.insert(key) {
                pending.push((provider.clone(), base));
            }
        }
        if pending.is_empty() {
            return Ok(0);
        }

        let cache = PricingCache::for_db_path_and_source(self.kernel.db_path(), &source);
        let cached = cache.load();
        let now = Utc::now();

        let mut hits: Vec<(String, RemoteReferenceEntry)> = Vec::new();
        let mut matched_targets: HashSet<String> = HashSet::new();
        let mut misses: Vec<(String, String)> = Vec::new();
        for (provider, model) in &pending {
            if let Some((base, entry)) = match_remote_reference(&cached.entries, provider, model) {
                matched_targets.insert(normalize_raw_model(model));
                hits.push((base, entry.clone()));
            } else {
                misses.push((provider.clone(), model.clone()));
            }
        }

        let mut channel = if cached.channel.trim().is_empty() {
            "cache".to_string()
        } else {
            cached.channel.clone()
        };

        if !misses.is_empty()
            && !cached.is_within_cooldown(now, Duration::seconds(PRICING_CACHE_COOLDOWN_SECS))
        {
            let cached_rate = rate;
            let fetched = tokio::task::spawn_blocking(move || fetcher(cached_rate))
                .await
                .map_err(|e| AppError::external(format!("定价拉取失败: {e}")))?;
            // The lazy path must never persist the live rate: only the explicit
            // online sync may change `usd_to_cny_rate` (spec entry 2).
            let (_live_rate, outcome) = fetched;

            let entries = if outcome.downgraded && outcome.entries.is_empty() {
                cached.entries.clone()
            } else {
                outcome.entries.clone()
            };
            if !outcome.downgraded {
                channel = outcome.channel.as_str().to_string();
            }
            // Cache failures must never block pricing.
            let _ = cache.record_fetch_outcome(&outcome, &now.to_rfc3339());

            for (provider, model) in misses {
                if let Some((base, entry)) = match_remote_reference(&entries, &provider, &model) {
                    matched_targets.insert(normalize_raw_model(&model));
                    hits.push((base, entry.clone()));
                }
            }
        }

        let synced_at = now.to_rfc3339();
        let mut written: HashSet<String> = HashSet::new();
        let mut count = 0usize;
        for (base, entry) in hits {
            // Canonicalize remote keys identically to full catalog sync so dated and
            // undated spellings never fork into duplicate rows.
            let Some(canonical_base) = canonical_base_model(&base) else {
                continue;
            };
            let key = normalize_model_name(&canonical_base);
            if key.is_empty() || !written.insert(key) {
                continue;
            }
            let price = LocalApiPrice {
                provider: entry.provider.clone(),
                source_channel: Some(channel.clone()),
                raw_currency: Some(entry.raw_currency.clone()),
                input_per_million: Some(entry.raw_input_per_million),
                cache_read_per_million: Some(entry.raw_cache_read_per_million),
                cache_write_per_million: Some(entry.raw_cache_write_per_million),
                reasoning_per_million: Some(entry.raw_reasoning_per_million),
                output_per_million: Some(entry.raw_output_per_million),
                synced_at: Some(synced_at.clone()),
            };
            upsert_local_api_price_sqlx(pool, &canonical_base, &price).await?;
            count += 1;
        }

        if create_empty {
            for (_provider, model) in &pending {
                if matched_targets.contains(&normalize_raw_model(model)) {
                    continue;
                }
                let base = normalize_model_name(model);
                if base.is_empty() {
                    continue;
                }
                count += usize::from(
                    upsert_local_api_price_sqlx(pool, &base, &LocalApiPrice::default())
                        .await
                        .is_ok(),
                );
            }
        }

        Ok(count)
    }
}

fn row_has_api_price(rows: &[LocalModelPricing], base_model_id: &str) -> bool {
    let key = normalize_model_name(base_model_id);
    if key.is_empty() {
        return false;
    }
    rows.iter()
        .find(|row| normalize_model_name(&row.base_model_id) == key)
        .is_some_and(LocalModelPricing::has_api_price)
}
