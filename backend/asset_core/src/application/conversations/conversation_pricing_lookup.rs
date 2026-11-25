//! Lazy, per-need pricing of unknown models.
//!
//! Lookup order is fixed: bundled seed → `local_model_pricing` → JSON cache →
//! remote API only when the cache is outside its cooldown. Each hit writes at most
//! one `local_model_pricing` reference row and never touches `override_*` /
//! `price_locked`.

use super::*;
use crate::backend::domain::conversations::local_pricing::{
    match_remote_reference, normalize_raw_model,
};
use crate::backend::domain::conversations::pricing::{
    canonical_base_model, is_dirty_model_name, normalize_model_name, RemoteReferenceEntry,
};
use crate::backend::infrastructure::conversations::pricing_cache::{
    PricingCache, RemoteReferenceCatalog, PRICING_CACHE_COOLDOWN_SECS, PRICING_CACHE_SCHEMA_VERSION,
};
use crate::backend::infrastructure::conversations::pricing_fetcher::TieredFetchOutcome;
use crate::backend::store::conversations::local_model_binding_repo::load_local_model_bindings_sqlx;
use crate::backend::store::conversations::local_pricing_repo::{
    load_local_model_pricing_sqlx, upsert_local_ref_price_sqlx, LocalModelPricing,
    LocalReferencePrice,
};
use chrono::{Duration, Utc};
use std::collections::HashSet;

impl AppService {
    /// Production entry point: prices unknown models, allowing a real remote fetch
    /// once the JSON cache cooldown has elapsed.
    pub(crate) async fn ensure_models_priced(
        &self,
        targets: &[(String, String)],
    ) -> AppResult<usize> {
        let fetcher = super::network_pricing_fetcher(self.db_path.clone());
        self.ensure_models_priced_inner(targets, false, fetcher)
            .await
    }

    #[cfg(test)]
    pub(crate) async fn ensure_models_priced_with_fetcher<Fetch>(
        &self,
        targets: &[(String, String)],
        fetcher: Fetch,
    ) -> AppResult<usize>
    where
        Fetch: FnOnce(f64) -> (f64, TieredFetchOutcome) + Send + 'static,
    {
        self.ensure_models_priced_inner(targets, false, fetcher)
            .await
    }

    /// Rebinding to an arbitrary base id: always materialise a local row (even an
    /// empty reference) so the user can price it manually later.
    pub(super) async fn ensure_target_priced_for_rebind<Fetch>(
        &self,
        target_id: &str,
        fetcher: Fetch,
    ) -> AppResult<usize>
    where
        Fetch: FnOnce(f64) -> (f64, TieredFetchOutcome) + Send + 'static,
    {
        self.ensure_models_priced_inner(&[(String::new(), target_id.to_string())], true, fetcher)
            .await
    }

    pub(super) async fn ensure_models_priced_inner<Fetch>(
        &self,
        targets: &[(String, String)],
        create_empty: bool,
        fetcher: Fetch,
    ) -> AppResult<usize>
    where
        Fetch: FnOnce(f64) -> (f64, TieredFetchOutcome) + Send + 'static,
    {
        if targets.is_empty() {
            return Ok(0);
        }
        let pool = self.db.pool();
        let tenant_id = self.tenant_id();
        let rate = load_usd_to_cny_rate_sqlx(pool, tenant_id)
            .await
            .unwrap_or(DEFAULT_USD_TO_CNY_RATE);

        let local_rows = load_local_model_pricing_sqlx(pool, tenant_id)
            .await
            .unwrap_or_default();
        let bindings = load_local_model_bindings_sqlx(pool, tenant_id)
            .await
            .unwrap_or_default();
        let ignore_set: HashSet<String> = bindings
            .iter()
            .filter(|b| b.action == crate::backend::store::conversations::local_model_binding_repo::LocalBindingAction::Ignore)
            .map(|b| normalize_raw_model(&b.raw_model_norm))
            .collect();
        let rebind_targets: std::collections::HashMap<String, String> = bindings
            .iter()
            .filter_map(|b| {
                if b.action
                    != crate::backend::store::conversations::local_model_binding_repo::LocalBindingAction::Rebind
                {
                    return None;
                }
                let target = b.target_base_model_id.as_deref().map(str::trim)?;
                (!target.is_empty())
                    .then(|| (normalize_raw_model(&b.raw_model_norm), target.to_string()))
            })
            .collect();
        let bundled = PriceCatalog::bundled_with_rate(rate);

        let mut pending: Vec<(String, String)> = Vec::new();
        let mut seen = HashSet::new();
        for (provider, model) in targets {
            let trimmed = model.trim();
            if trimmed.is_empty() || is_dirty_model_name(trimmed) {
                continue;
            }
            let norm = normalize_raw_model(trimmed);
            if ignore_set.contains(&norm) {
                continue;
            }
            // Everything downstream — the remote lookup key and the
            // `local_model_pricing` row key — is the canonical base, never the raw
            // display name.
            let base = match rebind_targets.get(&norm) {
                Some(target) => target.clone(),
                None => match canonical_base_model(trimmed) {
                    Some(base) => base,
                    None => continue,
                },
            };
            if row_is_effective(&local_rows, &base) {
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

        let cache = PricingCache::for_db_path(&self.db_path);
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
            if outcome.downgraded {
                // A failed fetch still counts as an attempt: advance `fetched_at`
                // while keeping the previously cached entries, so the 1h cooldown
                // holds instead of re-downloading on every scan.
                let catalog = RemoteReferenceCatalog {
                    schema_version: PRICING_CACHE_SCHEMA_VERSION,
                    channel: if cached.channel.trim().is_empty() {
                        outcome.channel.as_str().to_string()
                    } else {
                        cached.channel.clone()
                    },
                    catalog_version: if cached.catalog_version.trim().is_empty() {
                        outcome.catalog_version.clone()
                    } else {
                        cached.catalog_version.clone()
                    },
                    fetched_at: now.to_rfc3339(),
                    entries: cached.entries.clone(),
                };
                let _ = cache.save_atomic(&catalog);
            } else {
                channel = outcome.channel.as_str().to_string();
                let catalog = RemoteReferenceCatalog {
                    schema_version: PRICING_CACHE_SCHEMA_VERSION,
                    channel: channel.clone(),
                    catalog_version: outcome.catalog_version.clone(),
                    fetched_at: now.to_rfc3339(),
                    entries: outcome.entries.clone(),
                };
                // Cache failures must never block pricing.
                let _ = cache.save_atomic(&catalog);
            }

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
            let key = normalize_model_name(&base);
            if key.is_empty() || !written.insert(key) {
                continue;
            }
            let price = LocalReferencePrice {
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
            upsert_local_ref_price_sqlx(pool, tenant_id, &base, &price).await?;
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
                    upsert_local_ref_price_sqlx(
                        pool,
                        tenant_id,
                        &base,
                        &LocalReferencePrice::default(),
                    )
                    .await
                    .is_ok(),
                );
            }
        }

        Ok(count)
    }
}

fn has_reference_price(row: &LocalModelPricing) -> bool {
    row.ref_raw_input_per_million.unwrap_or(0.0) > 0.0
        || row.ref_raw_output_per_million.unwrap_or(0.0) > 0.0
}

fn row_is_effective(rows: &[LocalModelPricing], base_model_id: &str) -> bool {
    let key = normalize_model_name(base_model_id);
    if key.is_empty() {
        return false;
    }
    // Exact base match only: a legacy row keyed by a raw display name must never
    // shadow (or satisfy) the canonical base.
    rows.iter()
        .find(|row| normalize_model_name(&row.base_model_id) == key)
        .is_some_and(|row| row.price_locked || has_reference_price(row))
}
