use crate::pricing::local_pricing::LocalPricingResolver;
use crate::pricing::pricing::{round_money, MatchSource};
use crate::pricing::usage::UsageModelBreakdownDto;
use std::collections::HashMap;

use super::LoadedUsageRow;

/// Precedence for a bucket that mixes daily rows with different cost bases.
/// `host_reported` is authoritative, then catalog estimates, then explicit
/// `ignored` zeros. Any unknown basis ranks below all of them.
fn cost_basis_rank(basis: &str) -> u8 {
    match basis {
        "host_reported" => 3,
        "catalog_estimated" => 2,
        "ignored" => 1,
        _ => 0,
    }
}

#[derive(Clone)]
struct CachedModelResolution {
    bucket_key: String,
    matched_model_id: Option<String>,
    resolved_provider: Option<String>,
    unit_price_per_million: Option<f64>,
    api_unit_price_per_million: Option<f64>,
}

struct ModelAgg {
    matched_model_id: Option<String>,
    resolved_provider: Option<String>,
    unit_price_per_million: Option<f64>,
    api_unit_price_per_million: Option<f64>,
    provider_counts: HashMap<String, i64>,
    raw_model_counts: HashMap<String, i64>,
    requests: i64,
    total_tokens: i64,
    input_tokens: i64,
    output_tokens: i64,
    reasoning_tokens: i64,
    cache_tokens: i64,
    cost: f64,
    api_cost: f64,
    currency: String,
    cost_basis: String,
    api_cost_basis: String,
}

/// Aggregates daily usage buckets into base-model breakdown buckets while
/// preserving per-bucket raw model request counts and frequency ordering.
pub(super) struct ModelBreakdownAccumulator {
    resolution_cache: HashMap<(String, String), CachedModelResolution>,
    buckets: HashMap<String, ModelAgg>,
}

impl ModelBreakdownAccumulator {
    pub(super) fn new() -> Self {
        Self {
            resolution_cache: HashMap::new(),
            buckets: HashMap::new(),
        }
    }

    /// Adds one query-time-costed daily bucket. All counters are weighted by the
    /// bucket's request count so aggregated rows behave like the retired per-event
    /// stream.
    pub(super) fn record_row(
        &mut self,
        resolver: &LocalPricingResolver,
        row: &LoadedUsageRow,
        row_cost: f64,
        row_api_cost: f64,
    ) {
        let resolution = self.resolve_cached(resolver, &row.provider, &row.model);
        let requests = row.requests_count.max(0);
        let entry = self
            .buckets
            .entry(resolution.bucket_key.clone())
            .or_insert_with(|| ModelAgg {
                matched_model_id: resolution.matched_model_id.clone(),
                resolved_provider: resolution.resolved_provider.clone(),
                unit_price_per_million: resolution.unit_price_per_million,
                api_unit_price_per_million: resolution.api_unit_price_per_million,
                provider_counts: HashMap::new(),
                raw_model_counts: HashMap::new(),
                requests: 0,
                total_tokens: 0,
                input_tokens: 0,
                output_tokens: 0,
                reasoning_tokens: 0,
                cache_tokens: 0,
                cost: 0.0,
                api_cost: 0.0,
                currency: "CNY".to_string(),
                cost_basis: "none".to_string(),
                api_cost_basis: "none".to_string(),
            });

        if entry.resolved_provider.is_none() && resolution.resolved_provider.is_some() {
            entry.resolved_provider = resolution.resolved_provider;
        }
        if entry.unit_price_per_million.is_none() && resolution.unit_price_per_million.is_some() {
            entry.unit_price_per_million = resolution.unit_price_per_million;
        }
        if entry.api_unit_price_per_million.is_none()
            && resolution.api_unit_price_per_million.is_some()
        {
            entry.api_unit_price_per_million = resolution.api_unit_price_per_million;
        }

        let trimmed_provider = row.provider.trim();
        let provider_key = if trimmed_provider.is_empty() {
            row.provider.clone()
        } else {
            trimmed_provider.to_string()
        };
        *entry.provider_counts.entry(provider_key).or_insert(0) += requests;
        *entry.raw_model_counts.entry(row.model.clone()).or_insert(0) += requests;

        entry.requests += requests;
        entry.total_tokens += row.total_tokens;
        entry.input_tokens += row.input_tokens + row.cache_read_tokens + row.cache_write_tokens;
        entry.output_tokens += row.reasoning_tokens + row.output_tokens;
        entry.reasoning_tokens += row.reasoning_tokens;
        entry.cache_tokens += row.cache_read_tokens + row.cache_write_tokens;
        if row.cost_basis != "none" {
            entry.cost += row_cost;
            if cost_basis_rank(&row.cost_basis) >= cost_basis_rank(&entry.cost_basis) {
                entry.cost_basis = row.cost_basis.clone();
            }
        }
        if row.api_cost_basis != "none" {
            entry.api_cost += row_api_cost;
            if cost_basis_rank(&row.api_cost_basis) >= cost_basis_rank(&entry.api_cost_basis) {
                entry.api_cost_basis = row.api_cost_basis.clone();
            }
        }
    }

    fn resolve_cached(
        &mut self,
        resolver: &LocalPricingResolver,
        ev_provider: &str,
        ev_model: &str,
    ) -> CachedModelResolution {
        let cache_key = (ev_provider.to_string(), ev_model.to_string());
        if let Some(cached) = self.resolution_cache.get(&cache_key) {
            return cached.clone();
        }

        let api_unit_price_per_million = match resolver.resolve_reference(ev_provider, ev_model) {
            Some(resolved) if resolved.match_source == MatchSource::Ignored => Some(0.0),
            Some(resolved) if resolved.prices.has_price() => {
                Some(round_money(resolved.prices.input_per_million))
            }
            _ => None,
        };

        let resolved_val = match resolver.resolve(ev_provider, ev_model) {
            Some(resolved) if resolved.match_source == MatchSource::Ignored => {
                CachedModelResolution {
                    bucket_key: ev_model.to_string(),
                    matched_model_id: None,
                    resolved_provider: None,
                    unit_price_per_million: Some(0.0),
                    api_unit_price_per_million,
                }
            }
            Some(resolved) => {
                let unit_price = round_money(resolved.prices.input_per_million);
                match resolved.base_model_id {
                    Some(base) if !base.is_empty() => CachedModelResolution {
                        bucket_key: base.clone(),
                        matched_model_id: Some(base),
                        resolved_provider: None,
                        unit_price_per_million: Some(unit_price),
                        api_unit_price_per_million,
                    },
                    _ => CachedModelResolution {
                        bucket_key: ev_model.to_string(),
                        matched_model_id: None,
                        resolved_provider: None,
                        unit_price_per_million: Some(unit_price),
                        api_unit_price_per_million,
                    },
                }
            }
            None => CachedModelResolution {
                bucket_key: ev_model.to_string(),
                matched_model_id: None,
                resolved_provider: None,
                unit_price_per_million: None,
                api_unit_price_per_million,
            },
        };

        self.resolution_cache
            .insert(cache_key, resolved_val.clone());
        resolved_val
    }

    pub(super) fn into_sorted_dtos(self) -> Vec<UsageModelBreakdownDto> {
        let mut models = self
            .buckets
            .into_iter()
            .map(|(model, agg)| {
                let provider = agg.resolved_provider.unwrap_or_else(|| {
                    let mut providers: Vec<(String, i64)> =
                        agg.provider_counts.into_iter().collect();
                    providers.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                    providers
                        .into_iter()
                        .next()
                        .map(|(provider, _)| provider)
                        .unwrap_or_default()
                });

                let mut raw_models_with_counts: Vec<(String, i64)> =
                    agg.raw_model_counts.into_iter().collect();
                raw_models_with_counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                let raw_models = raw_models_with_counts
                    .into_iter()
                    .map(|(raw, _)| raw)
                    .collect();

                UsageModelBreakdownDto {
                    model,
                    provider,
                    requests_count: agg.requests,
                    total_tokens: agg.total_tokens,
                    input_tokens: agg.input_tokens,
                    output_tokens: agg.output_tokens,
                    reasoning_tokens: agg.reasoning_tokens,
                    cache_tokens: agg.cache_tokens,
                    cost: if agg.cost_basis == "none" {
                        None
                    } else {
                        Some(round_money(agg.cost))
                    },
                    api_cost: if agg.api_cost_basis == "none" {
                        None
                    } else {
                        Some(round_money(agg.api_cost))
                    },
                    currency: agg.currency,
                    cost_basis: agg.cost_basis,
                    api_cost_basis: agg.api_cost_basis,
                    unit_price_per_million: agg.unit_price_per_million,
                    api_unit_price_per_million: agg.api_unit_price_per_million,
                    raw_models,
                    matched_model_id: agg.matched_model_id,
                }
            })
            .collect::<Vec<_>>();
        models.sort_by_key(|item| std::cmp::Reverse(item.total_tokens));
        models
    }
}
