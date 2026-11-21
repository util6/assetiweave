//! Pure, in-memory local pricing resolver.
//!
//! Built once per request from `local_model_pricing` rows + `local_model_bindings`
//! rules + the bundled seed catalog and the current USD→CNY rate. It answers
//! `resolve(provider, raw_model)` with the strict 5-level priority:
//!
//! `Ignored → ManualRebind → UserOverride → AutoMatched → Unmatched`.
//!
//! Effective price rules:
//! - `price_locked = 1` → `override_*` (all-zero is a legal "priced as free").
//! - `price_locked = 0` → `ref_raw_* × (ref_raw_currency == "USD" ? rate : 1.0)`
//!   when `ref_raw_input > 0 || ref_raw_output > 0`; otherwise no valid reference.
//! - The bundled seed participates as a read-only fallback with the live rate.

use super::pricing::{
    candidate_model_names, normalize_model_name, strip_date_suffix, MatchSource, PriceCatalog,
    RemoteReferenceEntry,
};
use std::collections::HashMap;

/// Canonical binding key: `LOWER(TRIM(raw_model))`.
pub fn normalize_raw_model(raw_model: &str) -> String {
    raw_model.trim().to_ascii_lowercase()
}

/// One `local_model_pricing` row, expressed in domain terms.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LocalPricingRow {
    pub base_model_id: String,
    pub provider: String,
    pub ref_source_channel: Option<String>,
    pub ref_raw_currency: Option<String>,
    pub ref_raw_input_per_million: Option<f64>,
    pub ref_raw_cache_read_per_million: Option<f64>,
    pub ref_raw_cache_write_per_million: Option<f64>,
    pub ref_raw_reasoning_per_million: Option<f64>,
    pub ref_raw_output_per_million: Option<f64>,
    pub ref_synced_at: Option<String>,
    pub price_locked: bool,
    pub override_input_per_million: Option<f64>,
    pub override_cache_read_per_million: Option<f64>,
    pub override_cache_write_per_million: Option<f64>,
    pub override_reasoning_per_million: Option<f64>,
    pub override_output_per_million: Option<f64>,
}

impl LocalPricingRow {
    /// True when the row carries a usable unlocked reference snapshot.
    pub fn has_reference_price(&self) -> bool {
        let input = self.ref_raw_input_per_million.unwrap_or(0.0);
        let output = self.ref_raw_output_per_million.unwrap_or(0.0);
        input > 0.0 || output > 0.0
    }

    /// True when this row can answer a pricing query on its own.
    pub fn is_effective(&self) -> bool {
        self.price_locked || self.has_reference_price()
    }
}

/// A manual binding rule landed in `local_model_bindings`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalBindingAction {
    Ignore,
    Rebind(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalBindingRule {
    pub raw_model_norm: String,
    pub action: LocalBindingAction,
}

/// Effective per-million CNY prices for one component set.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct EffectivePrices {
    pub input_per_million: f64,
    pub cache_read_per_million: f64,
    pub cache_write_per_million: f64,
    pub reasoning_per_million: f64,
    pub output_per_million: f64,
}

impl EffectivePrices {
    pub fn has_price(&self) -> bool {
        self.input_per_million > 0.0 || self.output_per_million > 0.0
    }

    pub fn cost_cny(&self, usage: &TokenUsage) -> f64 {
        let total = (usage.input.max(0) as f64 / 1_000_000.0) * self.input_per_million
            + (usage.cache_read.max(0) as f64 / 1_000_000.0) * self.cache_read_per_million
            + (usage.cache_write.max(0) as f64 / 1_000_000.0) * self.cache_write_per_million
            + (usage.reasoning.max(0) as f64 / 1_000_000.0) * self.reasoning_per_million
            + (usage.output.max(0) as f64 / 1_000_000.0) * self.output_per_million;
        (total * 1_000_000.0).round() / 1_000_000.0
    }
}

/// Token counts for one usage record.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TokenUsage {
    pub input: i64,
    pub cache_read: i64,
    pub cache_write: i64,
    pub reasoning: i64,
    pub output: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedLocalPrice {
    pub prices: EffectivePrices,
    pub base_model_id: Option<String>,
    pub match_source: MatchSource,
    pub price_locked: bool,
    pub raw_currency: Option<String>,
    pub raw_input_per_million: Option<f64>,
    pub raw_output_per_million: Option<f64>,
}

impl ResolvedLocalPrice {
    fn ignored() -> Self {
        Self {
            prices: EffectivePrices::default(),
            base_model_id: None,
            match_source: MatchSource::Ignored,
            price_locked: true,
            raw_currency: None,
            raw_input_per_million: None,
            raw_output_per_million: None,
        }
    }
}

/// Result of the in-memory cost entry point reused by the usage dashboard.
#[derive(Debug, Clone, PartialEq)]
pub struct LocalCostEstimate {
    pub prices: EffectivePrices,
    pub cost_cny: f64,
    pub match_source: Option<MatchSource>,
    pub base_model_id: Option<String>,
    pub price_locked: bool,
}

pub struct LocalPricingResolver {
    rate: f64,
    rows_by_base: HashMap<String, LocalPricingRow>,
    /// `strip_date_suffix(base_model_id)` → canonical base id, for reverse lookups.
    stripped_bases: HashMap<String, String>,
    bindings: HashMap<String, LocalBindingRule>,
    bundled: PriceCatalog,
}

impl LocalPricingResolver {
    pub fn new(rate: f64, rows: Vec<LocalPricingRow>, bindings: Vec<LocalBindingRule>) -> Self {
        let mut rows_by_base = HashMap::with_capacity(rows.len());
        let mut stripped_bases = HashMap::new();
        for row in rows {
            let key = normalize_model_name(&row.base_model_id);
            if key.is_empty() {
                continue;
            }
            if let Some(stripped) = strip_date_suffix(&key) {
                stripped_bases.insert(stripped, key.clone());
            }
            rows_by_base.insert(key, row);
        }
        let bindings = bindings
            .into_iter()
            .map(|rule| (rule.raw_model_norm.clone(), rule))
            .collect();
        Self {
            rate,
            rows_by_base,
            stripped_bases,
            bindings,
            bundled: PriceCatalog::bundled_with_rate(rate),
        }
    }

    pub fn rate(&self) -> f64 {
        self.rate
    }

    pub fn row(&self, base_model_id: &str) -> Option<&LocalPricingRow> {
        let key = normalize_model_name(base_model_id);
        if key.is_empty() {
            return None;
        }
        if let Some(row) = self.rows_by_base.get(&key) {
            return Some(row);
        }
        self.stripped_bases
            .get(&key)
            .and_then(|canonical| self.rows_by_base.get(canonical))
    }

    pub fn is_ignored(&self, raw_model: &str) -> bool {
        let norm = normalize_raw_model(raw_model);
        self.bindings
            .get(&norm)
            .is_some_and(|rule| matches!(rule.action, LocalBindingAction::Ignore))
    }

    /// Strict 5-level resolution. `None` means `Unmatched`.
    pub fn resolve(&self, provider: &str, raw_model: &str) -> Option<ResolvedLocalPrice> {
        let trimmed = raw_model.trim();
        if trimmed.is_empty() {
            return None;
        }
        let norm = normalize_raw_model(trimmed);

        // Level 1 / 2: explicit binding rules.
        if let Some(rule) = self.bindings.get(&norm) {
            match &rule.action {
                LocalBindingAction::Ignore => return Some(ResolvedLocalPrice::ignored()),
                LocalBindingAction::Rebind(target) => {
                    let resolved = self
                        .resolve_base(target)
                        .or_else(|| self.resolve_bundled(provider, target));
                    return Some(match resolved {
                        Some(mut resolved) => {
                            resolved.match_source = MatchSource::ManualRebind;
                            resolved
                        }
                        None => ResolvedLocalPrice {
                            prices: EffectivePrices::default(),
                            base_model_id: Some(target.clone()),
                            match_source: MatchSource::ManualRebind,
                            price_locked: false,
                            raw_currency: None,
                            raw_input_per_million: None,
                            raw_output_per_million: None,
                        },
                    });
                }
            }
        }

        // Level 3 + 4: local rows keyed by the normalized raw model.
        if let Some((base, row)) = self.find_row(trimmed) {
            if row.price_locked {
                return Some(self.override_resolution(base, row));
            }
            if let Some(resolved) = self.reference_resolution(base, row) {
                return Some(resolved);
            }
        }

        // Level 4 fallback: bundled seed catalog.
        self.resolve_bundled(provider, trimmed)
    }

    /// In-memory cost entry point: tokens + raw model + provider → CNY cost.
    pub fn estimate_cost(
        &self,
        provider: &str,
        raw_model: &str,
        usage: &TokenUsage,
    ) -> Option<LocalCostEstimate> {
        let resolved = self.resolve(provider, raw_model)?;
        Some(LocalCostEstimate {
            cost_cny: resolved.prices.cost_cny(usage),
            prices: resolved.prices,
            match_source: Some(resolved.match_source),
            base_model_id: resolved.base_model_id,
            price_locked: resolved.price_locked,
        })
    }

    /// Resolve a base model id directly (used by rebind targets).
    pub fn resolve_base(&self, base_model_id: &str) -> Option<ResolvedLocalPrice> {
        let (base, row) = self.find_base_row(base_model_id)?;
        if row.price_locked {
            Some(self.override_resolution(base, row))
        } else {
            self.reference_resolution(base, row)
        }
    }

    fn find_row(&self, raw_model: &str) -> Option<(String, &LocalPricingRow)> {
        for candidate in candidate_model_names(raw_model) {
            if let Some((base, row)) = self.find_base_row(&candidate) {
                return Some((base, row));
            }
        }
        None
    }

    fn find_base_row(&self, base_model_id: &str) -> Option<(String, &LocalPricingRow)> {
        let key = normalize_model_name(base_model_id);
        if key.is_empty() {
            return None;
        }
        if let Some(row) = self.rows_by_base.get(&key) {
            return Some((row.base_model_id.clone(), row));
        }
        if let Some(canonical) = self.stripped_bases.get(&key) {
            if let Some(row) = self.rows_by_base.get(canonical) {
                return Some((row.base_model_id.clone(), row));
            }
        }
        None
    }

    fn override_resolution(&self, base: String, row: &LocalPricingRow) -> ResolvedLocalPrice {
        ResolvedLocalPrice {
            prices: EffectivePrices {
                input_per_million: row.override_input_per_million.unwrap_or(0.0),
                cache_read_per_million: row.override_cache_read_per_million.unwrap_or(0.0),
                cache_write_per_million: row.override_cache_write_per_million.unwrap_or(0.0),
                reasoning_per_million: row.override_reasoning_per_million.unwrap_or(0.0),
                output_per_million: row.override_output_per_million.unwrap_or(0.0),
            },
            base_model_id: Some(base),
            match_source: MatchSource::UserOverride,
            price_locked: true,
            raw_currency: None,
            raw_input_per_million: None,
            raw_output_per_million: None,
        }
    }

    fn reference_resolution(
        &self,
        base: String,
        row: &LocalPricingRow,
    ) -> Option<ResolvedLocalPrice> {
        if !row.has_reference_price() {
            return None;
        }
        let multiplier = if row
            .ref_raw_currency
            .as_deref()
            .is_some_and(|c| c.eq_ignore_ascii_case("USD"))
        {
            self.rate
        } else {
            1.0
        };
        let raw_input = row.ref_raw_input_per_million.unwrap_or(0.0);
        let raw_output = row.ref_raw_output_per_million.unwrap_or(0.0);
        Some(ResolvedLocalPrice {
            prices: EffectivePrices {
                input_per_million: raw_input * multiplier,
                cache_read_per_million: row.ref_raw_cache_read_per_million.unwrap_or(0.0)
                    * multiplier,
                cache_write_per_million: row.ref_raw_cache_write_per_million.unwrap_or(0.0)
                    * multiplier,
                reasoning_per_million: row.ref_raw_reasoning_per_million.unwrap_or(0.0)
                    * multiplier,
                output_per_million: raw_output * multiplier,
            },
            base_model_id: Some(base),
            match_source: MatchSource::AutoMatched,
            price_locked: false,
            raw_currency: row.ref_raw_currency.clone(),
            raw_input_per_million: Some(raw_input),
            raw_output_per_million: Some(raw_output),
        })
    }

    fn resolve_bundled(&self, provider: &str, raw_model: &str) -> Option<ResolvedLocalPrice> {
        let resolved = self.bundled.resolve_model(provider, raw_model)?;
        let entry = resolved.entry;
        Some(ResolvedLocalPrice {
            prices: EffectivePrices {
                input_per_million: entry.input_per_million,
                cache_read_per_million: entry.cache_read_per_million,
                cache_write_per_million: entry.cache_write_per_million,
                reasoning_per_million: entry.reasoning_per_million,
                output_per_million: entry.output_per_million,
            },
            base_model_id: Some(resolved.matched_model_id).filter(|id| !id.is_empty()),
            match_source: MatchSource::AutoMatched,
            price_locked: false,
            raw_currency: entry.raw_currency.clone(),
            raw_input_per_million: entry.raw_input_per_million,
            raw_output_per_million: entry.raw_output_per_million,
        })
    }
}

/// Match an offline reference entry for a raw model name.
///
/// Handles both direct keys and remote dated keys (`...-20250219`) by reverse-dating
/// them back to the local base. Returns the base id that should be written locally
/// plus the matched entry (in its original currency).
pub fn match_remote_reference<'a>(
    entries: &'a [RemoteReferenceEntry],
    provider: &str,
    raw_model: &str,
) -> Option<(String, &'a RemoteReferenceEntry)> {
    let candidates = candidate_model_names(raw_model);
    if candidates.is_empty() {
        return None;
    }
    let norm_provider = provider.trim().to_ascii_lowercase();

    let provider_rank = |entry: &RemoteReferenceEntry| {
        !norm_provider.is_empty() && entry.provider.eq_ignore_ascii_case(&norm_provider)
    };

    // Pass 1: exact base id match.
    let mut exact: Option<(bool, &RemoteReferenceEntry)> = None;
    for candidate in &candidates {
        for entry in entries {
            if !entry.has_price() || !entry.base_model_id.eq_ignore_ascii_case(candidate) {
                continue;
            }
            let rank = provider_rank(entry);
            if exact.is_none_or(|(best_rank, _)| rank && !best_rank) {
                exact = Some((rank, entry));
            }
        }
        if let Some((rank, entry)) = exact {
            if rank {
                return Some((entry.base_model_id.clone(), entry));
            }
        }
    }
    if let Some((_, entry)) = exact {
        return Some((entry.base_model_id.clone(), entry));
    }

    // Pass 2: remote dated key → local base reverse lookup; keep the newest date.
    let mut best: Option<(bool, String, String, &RemoteReferenceEntry)> = None;
    for candidate in &candidates {
        for entry in entries {
            if !entry.has_price() {
                continue;
            }
            let Some(stripped) = strip_date_suffix(entry.base_model_id.trim()) else {
                continue;
            };
            if !stripped.eq_ignore_ascii_case(candidate) {
                continue;
            }
            let date_suffix = entry.base_model_id[stripped.len()..].to_string();
            let rank = provider_rank(entry);
            let replace = best.as_ref().is_none_or(|(best_rank, best_date, ..)| {
                (rank && !*best_rank) || (rank == *best_rank && date_suffix > *best_date)
            });
            if replace {
                best = Some((rank, date_suffix, candidate.clone(), entry));
            }
        }
    }
    best.map(|(_, _, candidate, entry)| (candidate, entry))
}

#[cfg(test)]
#[path = "local_pricing_tests.rs"]
mod tests;
