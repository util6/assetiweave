//! Pure, in-memory local pricing resolver.
//!
//! Built once per request from `local_model_pricing` rows + `local_model_bindings`
//! rules + the bundled seed catalog and the current USD→CNY rate. Resolution is a
//! strict two-phase pipeline:
//!
//! 1. **Identity merge** (never reads `local_model_pricing`): the binding ledger
//!    (`ignore` / `rebind` / `auto`) decides the unique base model id, with a
//!    single-hop inheritance index (`canonical_rebinds`) so sibling variants under
//!    the same canonical base automatically inherit an unambiguous rebind rule.
//! 2. **Dual-track price lookup** (canonical base only): two orthogonal tracks,
//!    never overwriting or implicitly falling back into each other:
//!    - **Custom track** (`resolve_custom` / `resolve_base_custom`): reads only
//!      `custom_*` columns and converts USD→CNY using the live rate (all-zero is
//!      a legal explicit free price).
//!    - **API track** (`resolve_api` / `resolve_base_api`): reads `api_raw_*`
//!      columns, then falls back to the bundled seed catalog, converting USD→CNY
//!      using the live rate.

use super::pricing::{
    candidate_model_names, canonical_base_model, cny_multiplier, generate_hyphen_variant,
    normalize_model_name, round_money, strip_date_suffix, MatchSource, PriceCatalog,
    RemoteReferenceEntry,
};
use std::collections::HashMap;

/// Canonical binding key: `LOWER(TRIM(raw_model))`.
pub fn normalize_raw_model(raw_model: &str) -> String {
    raw_model.trim().to_ascii_lowercase()
}

/// One `local_model_pricing` row with symmetric `api_*` and `custom_*` tracks.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LocalPricingRow {
    pub base_model_id: String,
    pub provider: String,
    pub api_source_channel: Option<String>,
    pub api_raw_currency: Option<String>,
    pub api_raw_input_per_million: Option<f64>,
    pub api_raw_cache_read_per_million: Option<f64>,
    pub api_raw_cache_write_per_million: Option<f64>,
    pub api_raw_reasoning_per_million: Option<f64>,
    pub api_raw_output_per_million: Option<f64>,
    pub api_synced_at: Option<String>,
    pub custom_currency: Option<String>,
    pub custom_input_per_million: Option<f64>,
    pub custom_cache_read_per_million: Option<f64>,
    pub custom_cache_write_per_million: Option<f64>,
    pub custom_reasoning_per_million: Option<f64>,
    pub custom_output_per_million: Option<f64>,
    pub tag_ids: Vec<String>,
}

impl LocalPricingRow {
    /// True when any of the five custom rate columns is non-NULL (all-zero counts as configured).
    pub fn has_custom_price(&self) -> bool {
        self.custom_input_per_million.is_some()
            || self.custom_cache_read_per_million.is_some()
            || self.custom_cache_write_per_million.is_some()
            || self.custom_reasoning_per_million.is_some()
            || self.custom_output_per_million.is_some()
    }

    /// True when the row carries a usable API reference snapshot.
    pub fn has_api_price(&self) -> bool {
        let input = self.api_raw_input_per_million.unwrap_or(0.0);
        let output = self.api_raw_output_per_million.unwrap_or(0.0);
        input > 0.0 || output > 0.0
    }

    /// True when this row can answer a pricing query on either track.
    pub fn is_effective(&self) -> bool {
        self.has_custom_price() || self.has_api_price()
    }
}

/// One `local_model_bindings` row action, expressed in domain terms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalBindingAction {
    Auto(Option<String>),
    Rebind(String),
    Ignore,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalBindingRule {
    pub raw_model_norm: String,
    pub action: LocalBindingAction,
}

/// Per-million prices for one component set (either converted CNY or original currency).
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
        round_money(total)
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
    pub raw_prices: Option<EffectivePrices>,
    pub base_model_id: Option<String>,
    pub match_source: MatchSource,
    pub is_custom: bool,
    pub raw_currency: Option<String>,
    pub raw_input_per_million: Option<f64>,
    pub raw_output_per_million: Option<f64>,
}

impl ResolvedLocalPrice {
    fn ignored() -> Self {
        Self {
            prices: EffectivePrices::default(),
            raw_prices: None,
            base_model_id: None,
            match_source: MatchSource::Ignored,
            is_custom: false,
            raw_currency: None,
            raw_input_per_million: None,
            raw_output_per_million: None,
        }
    }
}

enum IdentityResolution {
    Ignored,
    Unmatched,
    Matched {
        base_model_id: String,
        source: MatchSource,
    },
}

enum CanonicalRebindTarget {
    Single(String),
    Ambiguous,
}

pub struct LocalPricingResolver {
    rate: f64,
    rows_by_base: HashMap<String, LocalPricingRow>,
    /// `strip_date_suffix(base_model_id)` → canonical base id, for reverse lookups.
    stripped_bases: HashMap<String, String>,
    bindings: HashMap<String, LocalBindingRule>,
    /// Read-only derived index: `canonical_base_model(rebind.raw_model_norm)` → unique target.
    canonical_rebinds: HashMap<String, CanonicalRebindTarget>,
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

        let mut canonical_rebinds: HashMap<String, CanonicalRebindTarget> = HashMap::new();
        for rule in &bindings {
            let LocalBindingAction::Rebind(target) = &rule.action else {
                continue;
            };
            let target = target.trim();
            if target.is_empty() {
                continue;
            }
            let Some(canon) = canonical_base_model(&rule.raw_model_norm) else {
                continue;
            };
            match canonical_rebinds.get_mut(&canon) {
                None => {
                    canonical_rebinds.insert(canon, CanonicalRebindTarget::Single(target.into()));
                }
                Some(CanonicalRebindTarget::Single(existing)) => {
                    if !existing.eq_ignore_ascii_case(target) {
                        canonical_rebinds.insert(canon, CanonicalRebindTarget::Ambiguous);
                    }
                }
                Some(CanonicalRebindTarget::Ambiguous) => {}
            }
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
            canonical_rebinds,
            bundled: PriceCatalog::bundled_with_rate(rate),
        }
    }

    #[allow(dead_code)]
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

    /// Single-hop canonical rebind fallback. Always reports `AutoMatched` so sibling
    /// rows do not display a dead "revert to auto" button meant for the direct rebind.
    fn apply_canonical_rebind(&self, base: String) -> String {
        let Some(canon) = canonical_base_model(&base) else {
            return base;
        };
        match self.canonical_rebinds.get(&canon) {
            Some(CanonicalRebindTarget::Single(target)) => target.clone(),
            _ => base,
        }
    }

    /// Phase 1 identity merge shared by pricing, sync, lookup, and model tag resolution.
    fn resolve_identity(&self, raw_model: &str) -> IdentityResolution {
        let trimmed = raw_model.trim();
        if trimmed.is_empty() {
            return IdentityResolution::Unmatched;
        }
        let norm = normalize_raw_model(trimmed);

        if let Some(rule) = self.bindings.get(&norm) {
            match &rule.action {
                LocalBindingAction::Ignore => IdentityResolution::Ignored,
                LocalBindingAction::Rebind(target) => {
                    Self::matched_target(target, MatchSource::ManualRebind)
                }
                LocalBindingAction::Auto(Some(target)) => {
                    let inherited = self.apply_canonical_rebind(target.clone());
                    Self::matched_target(&inherited, MatchSource::AutoMatched)
                }
                LocalBindingAction::Auto(None) => IdentityResolution::Unmatched,
            }
        } else {
            match canonical_base_model(trimmed) {
                Some(base) => IdentityResolution::Matched {
                    base_model_id: self.apply_canonical_rebind(base),
                    source: MatchSource::AutoMatched,
                },
                None => IdentityResolution::Unmatched,
            }
        }
    }

    fn matched_target(target: &str, source: MatchSource) -> IdentityResolution {
        let target = target.trim();
        if target.is_empty() {
            IdentityResolution::Unmatched
        } else {
            IdentityResolution::Matched {
                base_model_id: target.to_string(),
                source,
            }
        }
    }

    /// Resolves a raw model spelling into its pure binding identity without price pollution.
    pub fn resolve_raw_binding(
        &self,
        raw_model: &str,
    ) -> (Option<String>, Option<MatchSource>, bool) {
        match self.resolve_identity(raw_model) {
            IdentityResolution::Ignored => (None, Some(MatchSource::Ignored), true),
            IdentityResolution::Unmatched => (None, None, false),
            IdentityResolution::Matched {
                base_model_id,
                source,
            } => (Some(base_model_id), Some(source), false),
        }
    }

    /// Resolves any raw model spelling into its merged canonical base model id.
    pub fn resolve_base_model_id(&self, raw_model: &str) -> Option<String> {
        match self.resolve_identity(raw_model) {
            IdentityResolution::Matched { base_model_id, .. } => Some(base_model_id),
            IdentityResolution::Ignored | IdentityResolution::Unmatched => None,
        }
    }

    /// Returns tag ids persisted on a canonical base row, or `&[]` if absent.
    pub fn base_tag_ids(&self, base_model_id: &str) -> &[String] {
        self.row(base_model_id)
            .map(|row| row.tag_ids.as_slice())
            .unwrap_or(&[])
    }

    /// Resolves a raw model spelling to its canonical base's tag ids.
    pub fn resolve_tag_ids(&self, raw_model: &str) -> &[String] {
        let Some(base) = self.resolve_base_model_id(raw_model) else {
            return &[];
        };
        self.base_tag_ids(&base)
    }

    /// Track A · Pure custom price resolution (`custom_*` only, zero fallback to API).
    /// Returns `None` when unmatched or when no custom price is configured for the base.
    pub fn resolve_custom(&self, raw_model: &str) -> Option<ResolvedLocalPrice> {
        let (base, identity_source) = match self.resolve_identity(raw_model) {
            IdentityResolution::Ignored => return Some(ResolvedLocalPrice::ignored()),
            IdentityResolution::Unmatched => return None,
            IdentityResolution::Matched {
                base_model_id,
                source,
            } => (base_model_id, source),
        };
        let mut resolved = self.resolve_base_custom(&base)?;
        resolved.base_model_id = Some(base);
        resolved.match_source = match identity_source {
            MatchSource::ManualRebind => MatchSource::ManualRebind,
            _ => MatchSource::UserOverride,
        };
        Some(resolved)
    }

    /// Track B · Pure API price resolution (`api_raw_*` → bundled seed, zero custom override).
    /// Returns `None` when unmatched or when no API price exists for the base.
    pub fn resolve_api(&self, provider: &str, raw_model: &str) -> Option<ResolvedLocalPrice> {
        let (base, identity_source) = match self.resolve_identity(raw_model) {
            IdentityResolution::Ignored => return Some(ResolvedLocalPrice::ignored()),
            IdentityResolution::Unmatched => return None,
            IdentityResolution::Matched {
                base_model_id,
                source,
            } => (base_model_id, source),
        };
        let mut resolved = self.resolve_base_api(provider, &base)?;
        resolved.base_model_id = Some(base);
        resolved.match_source = match identity_source {
            MatchSource::ManualRebind => MatchSource::ManualRebind,
            _ => MatchSource::AutoMatched,
        };
        Some(resolved)
    }

    /// Resolve a canonical base model's custom price track only (USD/CNY converted via live rate).
    pub fn resolve_base_custom(&self, base_model_id: &str) -> Option<ResolvedLocalPrice> {
        let (row_base, row) = self.find_base_row(base_model_id)?;
        self.custom_resolution(row_base, row)
    }

    /// Resolve a canonical base model's API price track only (`api_raw_*` → bundled seed).
    pub fn resolve_base_api(
        &self,
        provider: &str,
        base_model_id: &str,
    ) -> Option<ResolvedLocalPrice> {
        if let Some((row_base, row)) = self.find_base_row(base_model_id) {
            if let Some(resolved) = self.api_resolution(row_base, row) {
                return Some(resolved);
            }
        }
        self.resolve_bundled(provider, base_model_id)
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
        for candidate in self.price_lookup_keys(base_model_id) {
            if let Some(row) = self.rows_by_base.get(&candidate) {
                return Some((row.base_model_id.clone(), row));
            }
            if let Some(canonical) = self.stripped_bases.get(&candidate) {
                if let Some(row) = self.rows_by_base.get(canonical) {
                    return Some((row.base_model_id.clone(), row));
                }
            }
        }
        None
    }

    fn price_lookup_keys(&self, base_model_id: &str) -> Vec<String> {
        let canonical = canonical_base_model(base_model_id).unwrap_or_else(|| {
            normalize_model_name(base_model_id)
                .trim_matches('*')
                .to_string()
        });
        let mut keys = candidate_model_names(&canonical);
        if let Some(variant) = generate_hyphen_variant(&canonical) {
            keys.push(variant);
        }
        keys.retain(|key| !key.is_empty());
        keys.sort();
        keys.dedup();
        keys
    }

    fn custom_resolution(&self, base: String, row: &LocalPricingRow) -> Option<ResolvedLocalPrice> {
        if !row.has_custom_price() {
            return None;
        }
        let currency = row
            .custom_currency
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_ascii_uppercase)
            .unwrap_or_else(|| "CNY".to_string());
        let multiplier = cny_multiplier(Some(currency.as_str()), self.rate);
        let raw_prices = EffectivePrices {
            input_per_million: round_money(row.custom_input_per_million.unwrap_or(0.0)),
            cache_read_per_million: round_money(row.custom_cache_read_per_million.unwrap_or(0.0)),
            cache_write_per_million: round_money(row.custom_cache_write_per_million.unwrap_or(0.0)),
            reasoning_per_million: round_money(row.custom_reasoning_per_million.unwrap_or(0.0)),
            output_per_million: round_money(row.custom_output_per_million.unwrap_or(0.0)),
        };
        Some(ResolvedLocalPrice {
            prices: EffectivePrices {
                input_per_million: round_money(raw_prices.input_per_million * multiplier),
                cache_read_per_million: round_money(raw_prices.cache_read_per_million * multiplier),
                cache_write_per_million: round_money(
                    raw_prices.cache_write_per_million * multiplier,
                ),
                reasoning_per_million: round_money(raw_prices.reasoning_per_million * multiplier),
                output_per_million: round_money(raw_prices.output_per_million * multiplier),
            },
            raw_prices: Some(raw_prices),
            base_model_id: Some(base),
            match_source: MatchSource::UserOverride,
            is_custom: true,
            raw_currency: Some(currency),
            raw_input_per_million: Some(raw_prices.input_per_million),
            raw_output_per_million: Some(raw_prices.output_per_million),
        })
    }

    fn api_resolution(&self, base: String, row: &LocalPricingRow) -> Option<ResolvedLocalPrice> {
        if !row.has_api_price() {
            return None;
        }
        let currency = row
            .api_raw_currency
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_ascii_uppercase)
            .unwrap_or_else(|| "USD".to_string());
        let multiplier = cny_multiplier(Some(currency.as_str()), self.rate);
        let raw_prices = EffectivePrices {
            input_per_million: round_money(row.api_raw_input_per_million.unwrap_or(0.0)),
            cache_read_per_million: round_money(row.api_raw_cache_read_per_million.unwrap_or(0.0)),
            cache_write_per_million: round_money(
                row.api_raw_cache_write_per_million.unwrap_or(0.0),
            ),
            reasoning_per_million: round_money(row.api_raw_reasoning_per_million.unwrap_or(0.0)),
            output_per_million: round_money(row.api_raw_output_per_million.unwrap_or(0.0)),
        };
        Some(ResolvedLocalPrice {
            prices: EffectivePrices {
                input_per_million: round_money(raw_prices.input_per_million * multiplier),
                cache_read_per_million: round_money(raw_prices.cache_read_per_million * multiplier),
                cache_write_per_million: round_money(
                    raw_prices.cache_write_per_million * multiplier,
                ),
                reasoning_per_million: round_money(raw_prices.reasoning_per_million * multiplier),
                output_per_million: round_money(raw_prices.output_per_million * multiplier),
            },
            raw_prices: Some(raw_prices),
            base_model_id: Some(base),
            match_source: MatchSource::AutoMatched,
            is_custom: false,
            raw_currency: Some(currency),
            raw_input_per_million: Some(raw_prices.input_per_million),
            raw_output_per_million: Some(raw_prices.output_per_million),
        })
    }

    fn resolve_bundled(&self, provider: &str, raw_model: &str) -> Option<ResolvedLocalPrice> {
        let resolved = self.bundled.resolve_model(provider, raw_model)?;
        let entry = resolved.entry;
        let raw_prices = EffectivePrices {
            input_per_million: entry
                .raw_input_per_million
                .unwrap_or(entry.input_per_million),
            cache_read_per_million: entry
                .raw_cache_read_per_million
                .unwrap_or(entry.cache_read_per_million),
            cache_write_per_million: entry
                .raw_cache_write_per_million
                .unwrap_or(entry.cache_write_per_million),
            reasoning_per_million: entry
                .raw_reasoning_per_million
                .unwrap_or(entry.reasoning_per_million),
            output_per_million: entry
                .raw_output_per_million
                .unwrap_or(entry.output_per_million),
        };
        Some(ResolvedLocalPrice {
            prices: EffectivePrices {
                input_per_million: entry.input_per_million,
                cache_read_per_million: entry.cache_read_per_million,
                cache_write_per_million: entry.cache_write_per_million,
                reasoning_per_million: entry.reasoning_per_million,
                output_per_million: entry.output_per_million,
            },
            raw_prices: Some(raw_prices),
            base_model_id: Some(resolved.matched_model_id).filter(|id| !id.is_empty()),
            match_source: MatchSource::AutoMatched,
            is_custom: false,
            raw_currency: entry.raw_currency.clone(),
            raw_input_per_million: Some(raw_prices.input_per_million),
            raw_output_per_million: Some(raw_prices.output_per_million),
        })
    }
}

/// Official first-party provider id (LiteLLM convention) inferred from a model family prefix.
fn first_party_provider_for_model(candidate: &str) -> Option<&'static str> {
    let lower = candidate.trim().to_ascii_lowercase();
    if lower.starts_with("claude") {
        Some("anthropic")
    } else if lower.starts_with("gpt")
        || lower.starts_with("chatgpt")
        || lower == "o1"
        || lower.starts_with("o1-")
        || lower == "o3"
        || lower.starts_with("o3-")
        || lower == "o4"
        || lower.starts_with("o4-")
    {
        Some("openai")
    } else if lower.starts_with("gemini") || lower.starts_with("gemma") {
        Some("gemini")
    } else if lower.starts_with("deepseek") {
        Some("deepseek")
    } else if lower.starts_with("qwen") || lower.starts_with("qwq") {
        Some("dashscope")
    } else if lower.starts_with("glm") || lower.starts_with("chatglm") {
        Some("zai")
    } else if lower.starts_with("kimi") || lower.starts_with("moonshot") {
        Some("moonshot")
    } else if lower.starts_with("minimax") {
        Some("minimax")
    } else if lower.starts_with("grok") {
        Some("xai")
    } else if lower.starts_with("mistral")
        || lower.starts_with("codestral")
        || lower.starts_with("mixtral")
        || lower.starts_with("pixtral")
    {
        Some("mistral")
    } else if lower.starts_with("command-r") || lower.starts_with("aya") {
        Some("cohere")
    } else {
        None
    }
}

/// Maps local app/vendor spellings to canonical remote provider ids; drops host-app names.
fn normalize_provider_hint(provider: &str) -> Option<String> {
    let lower = provider.trim().to_ascii_lowercase();
    match lower.as_str() {
        "" | "opencode" | "codex" | "claude-code" | "antigravity" | "codebuddy" | "zcode"
        | "local" | "custom" | "unknown" => None,
        "google" | "google_ai_studio" | "google-ai-studio" => Some("gemini".to_string()),
        "zhipu" | "zhipuai" | "bigmodel" | "zai" => Some("zai".to_string()),
        "alibaba" | "aliyun" | "dashscope" | "qwen" => Some("dashscope".to_string()),
        "x-ai" | "xai" => Some("xai".to_string()),
        other => Some(other.to_string()),
    }
}

fn provider_priority_tier(candidate: &str, entry_provider: &str) -> u8 {
    let ep = entry_provider.trim().to_ascii_lowercase();
    let first_party = first_party_provider_for_model(candidate);
    if first_party.is_some_and(|fp| ep == fp) {
        return 3;
    }
    if matches!(
        ep.as_str(),
        "coralbricks"
            | "perplexity"
            | "vercel_ai_gateway"
            | "github_copilot"
            | "qwencloud"
            | "deepinfra"
            | "openrouter"
            | "cloudflare"
            | "replicate"
            | "ai21"
    ) {
        return 0;
    }
    let is_authoritative_cloud = match first_party {
        Some("gemini") => matches!(ep.as_str(), "vertex_ai" | "vertex_ai-language-models"),
        Some("anthropic") => matches!(
            ep.as_str(),
            "vertex_ai" | "vertex_ai-anthropic_models" | "bedrock" | "bedrock_converse"
        ),
        Some("openai") => matches!(ep.as_str(), "azure" | "azure_ai"),
        Some("deepseek" | "dashscope" | "zai" | "moonshot" | "minimax") => matches!(
            ep.as_str(),
            "dashscope"
                | "tencent"
                | "azure_ai"
                | "together_ai"
                | "fireworks_ai"
                | "novita"
                | "volcengine"
                | "bailian"
        ),
        _ => false,
    };
    if is_authoritative_cloud {
        2
    } else {
        1
    }
}

/// Match an offline reference entry for a raw model name with deterministic first-party priority.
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
    let hint = normalize_provider_hint(provider);
    let hint_matches = |entry: &RemoteReferenceEntry| {
        hint.as_deref()
            .is_some_and(|h| entry.provider.eq_ignore_ascii_case(h))
    };

    // Pass 1: exact base id match ranked by (first-party tier, provider hint match,
    // candidate specificity, provider name).
    type ExactReferenceMatch<'a> = (
        (u8, bool, std::cmp::Reverse<usize>),
        &'a RemoteReferenceEntry,
    );
    let mut best_exact: Option<ExactReferenceMatch<'a>> = None;
    for (idx, candidate) in candidates.iter().enumerate() {
        for entry in entries {
            if !entry.has_price() || !entry.base_model_id.eq_ignore_ascii_case(candidate) {
                continue;
            }
            let tier = provider_priority_tier(candidate, &entry.provider);
            let score = (tier, hint_matches(entry), std::cmp::Reverse(idx));
            let replace = best_exact.as_ref().is_none_or(|(best_score, best_entry)| {
                score > *best_score
                    || (score == *best_score
                        && entry.provider.to_ascii_lowercase()
                            < best_entry.provider.to_ascii_lowercase())
            });
            if replace {
                best_exact = Some((score, entry));
            }
        }
    }
    if let Some((_, entry)) = best_exact {
        return Some((entry.base_model_id.clone(), entry));
    }

    // Pass 2: remote dated key → local base reverse lookup; prefer first-party tier,
    // provider hint, newest date suffix, and alphabetical provider.
    let mut best_dated: Option<((u8, bool, String), String, &'a RemoteReferenceEntry)> = None;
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
            let tier = provider_priority_tier(candidate, &entry.provider);
            let score = (tier, hint_matches(entry), date_suffix);
            let replace = best_dated
                .as_ref()
                .is_none_or(|(best_score, _, best_entry)| {
                    score > *best_score
                        || (score == *best_score
                            && entry.provider.to_ascii_lowercase()
                                < best_entry.provider.to_ascii_lowercase())
                });
            if replace {
                best_dated = Some((score, candidate.clone(), entry));
            }
        }
    }
    best_dated.map(|(_, candidate, entry)| (candidate, entry))
}

#[cfg(test)]
#[path = "local_pricing_tests.rs"]
mod tests;
