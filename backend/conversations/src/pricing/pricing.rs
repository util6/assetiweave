use serde::{Deserialize, Serialize};

pub use super::pricing_normalize::{
    base_model_id_from_catalog_key, candidate_model_names, canonical_base_model,
    generate_hyphen_variant, is_dirty_model_name, normalize_model_name, strip_date_suffix,
};
use super::pricing_normalize::{clean_base_id_from_pattern, matches_pattern, pattern_specificity};

pub const BUNDLED_MODEL_PRICES_JSON: &str =
    include_str!("../../../../builtin-assets/pricing/model_prices.json");

pub const DEFAULT_USD_TO_CNY_RATE: f64 = 7.25;

/// Fixed maximum decimal places for every monetary value (CNY and source currency).
///
/// Prices are approximate display values; quantising at every persistence/write
/// boundary removes binary float tails (e.g. `0.1359375000000001`) while still
/// preserving sub-cent cache prices and future cheaper models.
pub const MONEY_SCALE: f64 = 1_000_000.0;

/// Rounds a monetary value to at most 6 decimal places using half-away-from-zero.
/// Non-finite values are returned unchanged so validation can reject them upstream.
pub fn round_money(value: f64) -> f64 {
    if !value.is_finite() {
        return value;
    }
    (value * MONEY_SCALE).round() / MONEY_SCALE
}

/// CNY multiplier for an amount quoted in `raw_currency`.
///
/// USD amounts convert at the live USD→CNY rate; every other currency is assumed to
/// already be CNY-equivalent and is left untouched. Centralised so the reference
/// resolver, the dashboard and the lock snapshot all apply the same rule.
pub fn cny_multiplier(raw_currency: Option<&str>, usd_to_cny_rate: f64) -> f64 {
    match raw_currency {
        Some(currency) if currency.eq_ignore_ascii_case("USD") => usd_to_cny_rate,
        _ => 1.0,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RawBundledCatalog {
    pub catalog_version: String,
    pub updated_at: String,
    pub models: Vec<RawBundledModelPriceEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RawBundledModelPriceEntry {
    pub provider: String,
    pub model_patterns: Vec<String>,
    pub currency: String,
    pub input_per_million: f64,
    pub cache_read_per_million: f64,
    pub cache_write_per_million: f64,
    pub output_per_million: f64,
    pub reasoning_per_million: f64,
}

/// A single remote/reference price entry expressed in its **original currency**.
///
/// LiteLLM / OpenRouter parsers produce these without ever touching the USD→CNY rate;
/// conversion happens only inside the local pricing resolver at query time. The JSON
/// reference cache persists exactly this shape.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "snake_case")]
pub struct RemoteReferenceEntry {
    pub base_model_id: String,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub raw_currency: String,
    #[serde(default)]
    pub raw_input_per_million: f64,
    #[serde(default)]
    pub raw_cache_read_per_million: f64,
    #[serde(default)]
    pub raw_cache_write_per_million: f64,
    #[serde(default)]
    pub raw_reasoning_per_million: f64,
    #[serde(default)]
    pub raw_output_per_million: f64,
}

impl RemoteReferenceEntry {
    /// True when the entry carries a usable reference price.
    pub fn has_price(&self) -> bool {
        self.raw_input_per_million > 0.0 || self.raw_output_per_million > 0.0
    }

    #[allow(dead_code)]
    pub fn is_usd(&self) -> bool {
        self.raw_currency.eq_ignore_ascii_case("USD")
    }
}

/// A normalized CNY price entry, used only for the built-in bundled seed catalog.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct ModelPriceEntry {
    pub provider: String,
    pub model_patterns: Vec<String>,
    pub currency: String, // Always "CNY" for the bundled catalog
    pub input_per_million: f64,
    pub cache_read_per_million: f64,
    pub cache_write_per_million: f64,
    pub output_per_million: f64,
    pub reasoning_per_million: f64,
    #[serde(default)]
    pub raw_currency: Option<String>,
    #[serde(default)]
    pub raw_input_per_million: Option<f64>,
    #[serde(default)]
    pub raw_cache_read_per_million: Option<f64>,
    #[serde(default)]
    pub raw_cache_write_per_million: Option<f64>,
    #[serde(default)]
    pub raw_reasoning_per_million: Option<f64>,
    #[serde(default)]
    pub raw_output_per_million: Option<f64>,
    #[serde(default)]
    pub source_channel: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PriceCatalog {
    pub catalog_version: String,
    pub updated_at: String,
    pub usd_to_cny_rate: f64,
    pub models: Vec<ModelPriceEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[allow(dead_code)]
pub struct CostCalculation {
    pub catalog_version: String,
    pub estimated_cost: f64,
    pub currency: String, // Always "CNY"
}

/// Resolution provenance for a pricing match.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchSource {
    Ignored,
    ManualRebind,
    UserOverride,
    AutoMatched,
}

impl MatchSource {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Ignored => "ignored",
            Self::ManualRebind => "manual_rebind",
            Self::UserOverride => "user_override",
            Self::AutoMatched => "auto_matched",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedModelMatch<'a> {
    pub entry: &'a ModelPriceEntry,
    pub matched_model_id: String,
    pub match_source: MatchSource,
}

impl PriceCatalog {
    #[allow(dead_code)]
    pub fn new(
        catalog_version: String,
        updated_at: String,
        usd_to_cny_rate: f64,
        mut models: Vec<ModelPriceEntry>,
    ) -> Self {
        let bundled = Self::bundled_with_rate(usd_to_cny_rate);
        models.extend(bundled.models);
        Self {
            catalog_version,
            updated_at,
            usd_to_cny_rate,
            models,
        }
    }

    #[allow(dead_code)]
    pub fn bundled() -> Self {
        Self::bundled_with_rate(DEFAULT_USD_TO_CNY_RATE)
    }

    pub fn bundled_with_rate(rate: f64) -> Self {
        let raw: RawBundledCatalog = serde_json::from_str(BUNDLED_MODEL_PRICES_JSON)
            .expect("bundled model_prices.json must be valid");

        let models = raw
            .models
            .into_iter()
            .map(|m| {
                let multiplier = cny_multiplier(Some(&m.currency), rate);
                ModelPriceEntry {
                    provider: m.provider,
                    model_patterns: m.model_patterns,
                    currency: "CNY".to_string(),
                    input_per_million: round_money(m.input_per_million * multiplier),
                    cache_read_per_million: round_money(m.cache_read_per_million * multiplier),
                    cache_write_per_million: round_money(m.cache_write_per_million * multiplier),
                    output_per_million: round_money(m.output_per_million * multiplier),
                    reasoning_per_million: round_money(m.reasoning_per_million * multiplier),
                    raw_currency: Some(m.currency),
                    raw_input_per_million: Some(round_money(m.input_per_million)),
                    raw_cache_read_per_million: Some(round_money(m.cache_read_per_million)),
                    raw_cache_write_per_million: Some(round_money(m.cache_write_per_million)),
                    raw_reasoning_per_million: Some(round_money(m.reasoning_per_million)),
                    raw_output_per_million: Some(round_money(m.output_per_million)),
                    source_channel: "bundled".to_string(),
                }
            })
            .collect();

        Self {
            catalog_version: raw.catalog_version,
            updated_at: raw.updated_at,
            usd_to_cny_rate: rate,
            models,
        }
    }

    #[allow(dead_code)]
    pub fn normalize_model_name(raw: &str) -> String {
        normalize_model_name(raw)
    }

    pub fn candidate_model_names(raw: &str) -> Vec<String> {
        candidate_model_names(raw)
    }

    #[allow(dead_code)]
    pub fn matches_pattern(pattern: &str, candidate: &str) -> bool {
        matches_pattern(pattern, candidate)
    }

    /// Calculates specificity score for pattern matching against candidate.
    /// Exact match gets 10,000 + length. Wildcards get count of non-wildcard chars.
    pub fn pattern_specificity(pattern: &str, candidate: &str) -> Option<usize> {
        pattern_specificity(pattern, candidate)
    }

    pub fn resolve_model(&self, provider: &str, raw_model: &str) -> Option<ResolvedModelMatch<'_>> {
        self.resolve_model_with_score(provider, raw_model)
            .map(|(resolved, _)| resolved)
    }

    /// Universal normalization + specificity scoring match over the bundled catalog.
    fn resolve_model_with_score(
        &self,
        provider: &str,
        raw_model: &str,
    ) -> Option<(ResolvedModelMatch<'_>, usize)> {
        let candidates = Self::candidate_model_names(raw_model);
        if candidates.is_empty() {
            return None;
        }
        let norm_provider = provider.trim().to_ascii_lowercase();

        let mut best: Option<((usize, bool), &ModelPriceEntry, &str, &str)> = None;

        for candidate in &candidates {
            for entry in &self.models {
                if entry.input_per_million <= 0.0 && entry.output_per_million <= 0.0 {
                    continue;
                }

                let provider_match = entry.provider.eq_ignore_ascii_case(&norm_provider)
                    || norm_provider.is_empty()
                    || entry.provider.is_empty();

                for pattern in &entry.model_patterns {
                    let pat_key = base_model_id_from_catalog_key(pattern);
                    let Some(score) = Self::pattern_specificity(pat_key, candidate) else {
                        continue;
                    };
                    let total_score = if provider_match { score + 50 } else { score };
                    if total_score == 0 {
                        continue;
                    }
                    let rank = (total_score, !pat_key.starts_with('*'));
                    if best.is_none_or(|(best_rank, ..)| rank > best_rank) {
                        best = Some((rank, entry, pattern.as_str(), candidate.as_str()));
                    }
                }
            }
        }

        let ((win_score, ..), win_entry, win_pattern, win_candidate) = best?;

        let matched_model_id = clean_base_id_from_pattern(win_pattern, Some(win_candidate));
        Some((
            ResolvedModelMatch {
                entry: win_entry,
                matched_model_id,
                match_source: MatchSource::AutoMatched,
            },
            win_score,
        ))
    }

    #[allow(dead_code)]
    pub fn find_model_with_score(
        &self,
        provider: &str,
        model: &str,
    ) -> Option<(&ModelPriceEntry, usize)> {
        self.resolve_model_with_score(provider, model)
            .map(|(resolved, score)| (resolved.entry, score))
    }

    #[allow(dead_code)]
    pub fn find_model(&self, provider: &str, model: &str) -> Option<&ModelPriceEntry> {
        self.resolve_model(provider, model).map(|r| r.entry)
    }

    #[allow(clippy::too_many_arguments)]
    #[allow(dead_code)]
    pub fn calculate_cost(
        &self,
        provider: &str,
        model: &str,
        input_tokens: i64,
        cache_read_tokens: i64,
        cache_write_tokens: i64,
        reasoning_tokens: i64,
        output_tokens: i64,
    ) -> Option<CostCalculation> {
        let resolved = self.resolve_model(provider, model)?;
        let entry = resolved.entry;
        let input_cost = (input_tokens.max(0) as f64 / 1_000_000.0) * entry.input_per_million;
        let cache_read_cost =
            (cache_read_tokens.max(0) as f64 / 1_000_000.0) * entry.cache_read_per_million;
        let cache_write_cost =
            (cache_write_tokens.max(0) as f64 / 1_000_000.0) * entry.cache_write_per_million;
        let reasoning_cost =
            (reasoning_tokens.max(0) as f64 / 1_000_000.0) * entry.reasoning_per_million;
        let output_cost = (output_tokens.max(0) as f64 / 1_000_000.0) * entry.output_per_million;

        let total_cost =
            input_cost + cache_read_cost + cache_write_cost + reasoning_cost + output_cost;

        Some(CostCalculation {
            catalog_version: self.catalog_version.clone(),
            estimated_cost: round_money(total_cost),
            currency: "CNY".to_string(),
        })
    }
}

#[cfg(test)]
#[path = "pricing_tests.rs"]
mod tests;
