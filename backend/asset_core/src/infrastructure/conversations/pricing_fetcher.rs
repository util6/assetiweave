use super::pricing_source::PricingCatalogSource;
use crate::backend::domain::conversations::pricing::{
    is_dirty_model_name, round_money, RemoteReferenceEntry, DEFAULT_USD_TO_CNY_RATE,
};
use crate::backend::infrastructure::http_client::{
    get_with_redirects, read_response_text_with_limit, shared_http_client,
    shared_proxied_http_client,
};
use crate::backend::infrastructure::{InfraError, InfraResult};
use reqwest::header::HeaderMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

pub const EXCHANGE_RATE_API_URL: &str = "https://open.er-api.com/v6/latest/USD";
pub const LITELLM_PRIMARY_URL: &str =
    "https://raw.githubusercontent.com/BerriAI/litellm/main/model_prices_and_context_window.json";
pub const LITELLM_MIRROR_URL: &str =
    "https://cdn.jsdelivr.net/gh/BerriAI/litellm@main/model_prices_and_context_window.json";
pub const OPENROUTER_MODELS_URL: &str = "https://openrouter.ai/api/v1/models";

/// 远端价格目录（LiteLLM / OpenRouter 全量 JSON）拉取超时。
///
/// 该 JSON 体积处于数 MB 到数十 MB 量级，慢速网络下 4 秒级别的短超时会让同步静默
/// 退回缓存/内置目录，因此放宽到 15 秒级别；与汇率接口的短超时彼此独立，
/// 严禁复用同一个常量。
pub const FETCH_TIMEOUT_SECS: u64 = 15;
/// 汇率接口独立短超时：汇率只是附属信息，不能拖累价格目录拉取。
pub const RATE_FETCH_TIMEOUT_SECS: u64 = 3;
/// 远端或本地价格目录响应体上限（32 MiB），防止异常大文件耗尽内存。
pub const MAX_PRICING_RESPONSE_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PricingSourceChannel {
    LiteLlm,
    OpenRouter,
    Custom,
    Cache,
    Bundled,
}

impl PricingSourceChannel {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::LiteLlm => "litellm",
            Self::OpenRouter => "openrouter",
            Self::Custom => "custom",
            Self::Cache => "cache",
            Self::Bundled => "bundled",
        }
    }
}

fn fetch_url_text(url: &str, timeout_secs: u64, max_bytes: u64) -> Result<String, String> {
    let client = if PricingCatalogSource::is_loopback_http(url) {
        // Loopback addresses bypass system/env proxies so local mock servers and
        // developer relays are never hijacked by desktop proxy tools.
        shared_http_client()
    } else {
        shared_proxied_http_client()
    }
    .map_err(|e| e.to_string())?;

    let resp = get_with_redirects(
        &client,
        url,
        HeaderMap::new(),
        Duration::from_secs(timeout_secs),
    )
    .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status().as_u16()));
    }
    read_response_text_with_limit(resp, max_bytes).map_err(|e| e.to_string())
}

pub struct TieredFetchOutcome {
    pub channel: PricingSourceChannel,
    /// Raw-currency reference entries. Currency conversion happens in the resolver.
    pub entries: Vec<RemoteReferenceEntry>,
    pub rate: f64,
    pub catalog_version: String,
    /// 所有远端渠道均不可达、最终回落到本地缓存或内置目录时为 true。
    pub downgraded: bool,
    /// 降级原因说明（仅在 `downgraded` 为 true 时存在）。
    pub warning: Option<String>,
}

/// Fetches the latest USD to CNY exchange rate from open API with fallback.
pub fn fetch_usd_to_cny_rate() -> Option<f64> {
    let body = fetch_url_text(EXCHANGE_RATE_API_URL, RATE_FETCH_TIMEOUT_SECS, 1024 * 1024).ok()?;
    let json: Value = serde_json::from_str(&body).ok()?;
    let cny = json.get("rates")?.get("CNY")?.as_f64()?;
    if cny > 0.0 {
        Some(cny)
    } else {
        None
    }
}

struct RawPriceRates {
    input_per_million: f64,
    cache_read_per_million: f64,
    cache_write_per_million: f64,
    reasoning_per_million: f64,
    output_per_million: f64,
}

fn cleaned_entry(
    provider: &str,
    raw_currency: &str,
    base_model_id: String,
    rates: RawPriceRates,
) -> Option<RemoteReferenceEntry> {
    if base_model_id.trim().is_empty() || is_dirty_model_name(&base_model_id) {
        return None;
    }
    Some(RemoteReferenceEntry {
        base_model_id,
        provider: provider.trim().to_string(),
        raw_currency: raw_currency.to_string(),
        raw_input_per_million: round_money(rates.input_per_million),
        raw_cache_read_per_million: round_money(rates.cache_read_per_million),
        raw_cache_write_per_million: round_money(rates.cache_write_per_million),
        raw_reasoning_per_million: round_money(rates.reasoning_per_million),
        raw_output_per_million: round_money(rates.output_per_million),
    })
}

/// Parses the LiteLLM catalog while keeping the original currency.
///
/// Native-CNY providers (DeepSeek / Qwen) are tagged `CNY`; everything else is `USD`.
/// Zero-price rows and dirty keys are filtered out.
pub fn parse_litellm_json(raw_json: &str) -> InfraResult<Vec<RemoteReferenceEntry>> {
    let map: serde_json::Map<String, Value> = serde_json::from_str(raw_json)
        .map_err(|e| InfraError::external(format!("failed to parse litellm json: {e}")))?;

    let mut entries = Vec::with_capacity(map.len());

    for (model_key, val) in map {
        let obj = match val.as_object() {
            Some(o) => o,
            None => continue,
        };

        let input_per_token = obj
            .get("input_cost_per_token")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let output_per_token = obj
            .get("output_cost_per_token")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let cache_read_per_token = obj
            .get("cache_read_input_token_cost")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let cache_write_per_token = obj
            .get("cache_creation_input_token_cost")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);

        if input_per_token == 0.0 && output_per_token == 0.0 {
            continue;
        }

        let provider = obj
            .get("litellm_provider")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();

        let is_native_cny = provider.eq_ignore_ascii_case("deepseek")
            || provider.eq_ignore_ascii_case("qwen")
            || model_key.starts_with("deepseek")
            || model_key.starts_with("qwen");
        let raw_currency = if is_native_cny { "CNY" } else { "USD" };

        let base_model_id = extract_base_model_id_from_remote_key(&model_key);
        if let Some(entry) = cleaned_entry(
            &provider,
            raw_currency,
            base_model_id,
            RawPriceRates {
                input_per_million: input_per_token * 1_000_000.0,
                cache_read_per_million: cache_read_per_token * 1_000_000.0,
                cache_write_per_million: cache_write_per_token * 1_000_000.0,
                reasoning_per_million: output_per_token * 1_000_000.0,
                output_per_million: output_per_token * 1_000_000.0,
            },
        ) {
            entries.push(entry);
        }
    }

    Ok(entries)
}

/// Canonical native base model id from a remote key (`azure_ai/FW-GLM-5` → `glm-5`).
pub fn extract_base_model_id_from_remote_key(key: &str) -> String {
    extract_patterns_from_remote_key(key)
        .into_iter()
        .next()
        .unwrap_or_default()
}

pub fn extract_patterns_from_remote_key(key: &str) -> Vec<String> {
    let k_lower = key.trim().to_ascii_lowercase();
    let mut patterns = Vec::new();
    if k_lower.is_empty() {
        return patterns;
    }

    let parts: Vec<&str> = k_lower.split('/').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        patterns.push(k_lower.clone());
        patterns.push(format!("{}*", k_lower));
        return patterns;
    }

    let last = parts[parts.len() - 1];
    let mut clean_last = last;
    if let Some(stripped) = clean_last.strip_prefix("fw-") {
        clean_last = stripped;
    } else if let Some(stripped) = clean_last.strip_prefix("@cf/") {
        clean_last = stripped;
    } else if let Some(stripped) = clean_last.strip_prefix("minimax.") {
        clean_last = stripped;
    }

    for sfx in [":batch", ":free", "-free", "_free"] {
        if let Some(stripped) = clean_last.strip_suffix(sfx) {
            clean_last = stripped;
            break;
        }
    }

    // Ensure model_patterns[0] is the canonical native base model_id
    if clean_last.len() >= 2 && clean_last != "*" {
        patterns.push(clean_last.to_string());
        if clean_last.len() > 2 {
            patterns.push(format!("{}*", clean_last));
        }
    }

    patterns.push(k_lower.clone());
    patterns.push(format!("{}*", k_lower));

    for item in [clean_last, last] {
        if item.len() > 2 && item != "*" {
            patterns.push(item.to_string());
            patterns.push(format!("{}*", item));
            if let Some(v) =
                crate::backend::domain::conversations::pricing::generate_hyphen_variant(item)
            {
                patterns.push(v.clone());
                patterns.push(format!("{}*", v));
            }
        }
    }

    if parts.len() >= 2 && clean_last.len() > 2 {
        let vendor = parts[parts.len() - 2];
        let vendor_and_model = format!("{}/{}", vendor, clean_last);
        patterns.push(vendor_and_model.clone());
        patterns.push(format!("{}*", vendor_and_model));
    }

    let mut seen = std::collections::HashSet::new();
    patterns.retain(|p| p != "*" && !p.is_empty() && seen.insert(p.clone()));
    patterns
}

/// Parses the OpenRouter catalog while keeping USD as the original currency.
pub fn parse_openrouter_json(raw_json: &str) -> InfraResult<Vec<RemoteReferenceEntry>> {
    let root: Value = serde_json::from_str(raw_json)
        .map_err(|e| InfraError::external(format!("failed to parse openrouter json: {e}")))?;

    let data = root
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| InfraError::external("missing 'data' array in openrouter response"))?;

    let mut entries = Vec::with_capacity(data.len());

    for item in data {
        let model_id = match item.get("id").and_then(Value::as_str) {
            Some(id) if !id.trim().is_empty() => id.trim(),
            _ => continue,
        };

        let pricing = match item.get("pricing") {
            Some(p) => p,
            None => continue,
        };

        let parse_cost = |field: &str| -> f64 {
            pricing
                .get(field)
                .and_then(|v| {
                    if let Some(num) = v.as_f64() {
                        Some(num)
                    } else if let Some(s) = v.as_str() {
                        s.parse::<f64>().ok()
                    } else {
                        None
                    }
                })
                .unwrap_or(0.0)
        };

        let prompt_cost = parse_cost("prompt");
        let completion_cost = parse_cost("completion");

        if prompt_cost == 0.0 && completion_cost == 0.0 {
            continue;
        }

        let input_per_million = prompt_cost * 1_000_000.0;
        let output_per_million = completion_cost * 1_000_000.0;
        let provider = model_id.split('/').next().unwrap_or("").trim().to_string();
        let base_model_id = extract_base_model_id_from_remote_key(model_id);

        if let Some(entry) = cleaned_entry(
            &provider,
            "USD",
            base_model_id,
            RawPriceRates {
                input_per_million,
                cache_read_per_million: input_per_million * 0.25,
                cache_write_per_million: input_per_million,
                reasoning_per_million: output_per_million,
                output_per_million,
            },
        ) {
            entries.push(entry);
        }
    }

    Ok(entries)
}

/// Parses a custom pricing catalog JSON payload in either OpenRouter (`{ data: [...] }`)
/// or LiteLLM (top-level model map) format.
pub fn parse_custom_pricing_json(raw: &str) -> InfraResult<Vec<RemoteReferenceEntry>> {
    let root: Value = serde_json::from_str(raw)
        .map_err(|e| InfraError::Validation(format!("价格源 JSON 解析失败: {e}")))?;
    let looks_like_openrouter = root
        .as_object()
        .and_then(|obj| obj.get("data"))
        .is_some_and(Value::is_array);

    let entries = if looks_like_openrouter {
        parse_openrouter_json(raw).or_else(|_| parse_litellm_json(raw))?
    } else {
        parse_litellm_json(raw).or_else(|_| parse_openrouter_json(raw))?
    };

    if entries.is_empty() {
        return Err(InfraError::Validation(
            "未解析出有效模型价格条目".to_string(),
        ));
    }
    Ok(entries)
}

/// 远端目录是否可用：LiteLLM 主站/镜像优先，其次 OpenRouter；均需解析出足够条目。
fn fetch_remote_catalog(rate: f64) -> Option<TieredFetchOutcome> {
    let now_date = chrono::Utc::now().format("%Y-%m-%d").to_string();

    for url in [LITELLM_PRIMARY_URL, LITELLM_MIRROR_URL] {
        let Ok(text) = fetch_url_text(url, FETCH_TIMEOUT_SECS, MAX_PRICING_RESPONSE_BYTES) else {
            continue;
        };
        let Ok(entries) = parse_litellm_json(&text) else {
            continue;
        };
        if entries.len() >= 20 {
            return Some(TieredFetchOutcome {
                channel: PricingSourceChannel::LiteLlm,
                entries,
                rate: rate.max(0.0),
                catalog_version: format!("litellm-{now_date}"),
                downgraded: false,
                warning: None,
            });
        }
    }

    if let Ok(text) = fetch_url_text(
        OPENROUTER_MODELS_URL,
        FETCH_TIMEOUT_SECS,
        MAX_PRICING_RESPONSE_BYTES,
    ) {
        if let Ok(entries) = parse_openrouter_json(&text) {
            if entries.len() >= 20 {
                return Some(TieredFetchOutcome {
                    channel: PricingSourceChannel::OpenRouter,
                    entries,
                    rate: rate.max(0.0),
                    catalog_version: format!("openrouter-{now_date}"),
                    downgraded: false,
                    warning: None,
                });
            }
        }
    }

    None
}

fn fetch_custom_catalog(source: &str, rate: f64) -> Result<TieredFetchOutcome, String> {
    let raw = if source.starts_with("http://") || source.starts_with("https://") {
        fetch_url_text(source, FETCH_TIMEOUT_SECS, MAX_PRICING_RESPONSE_BYTES)?
    } else {
        let meta = std::fs::metadata(source).map_err(|e| format!("读取本地文件失败: {e}"))?;
        if meta.len() > MAX_PRICING_RESPONSE_BYTES {
            return Err(format!(
                "本地价格文件超过 {} MiB 上限",
                MAX_PRICING_RESPONSE_BYTES / (1024 * 1024)
            ));
        }
        std::fs::read_to_string(source).map_err(|e| format!("读取本地文件失败: {e}"))?
    };

    let entries = parse_custom_pricing_json(&raw).map_err(|e| e.to_string())?;
    let now_date = chrono::Utc::now().format("%Y-%m-%d").to_string();
    Ok(TieredFetchOutcome {
        channel: PricingSourceChannel::Custom,
        entries,
        rate: rate.max(0.0),
        catalog_version: format!("custom-{now_date}"),
        downgraded: false,
        warning: None,
    })
}

fn is_usable_reference(entry: &RemoteReferenceEntry) -> bool {
    entry.has_price() && !is_dirty_model_name(&entry.base_model_id)
}

fn downgraded_outcome(
    rate: f64,
    cached_entries: Vec<RemoteReferenceEntry>,
    cache_warning: String,
    bundled_warning: String,
) -> TieredFetchOutcome {
    let reference_cache: Vec<RemoteReferenceEntry> = cached_entries
        .into_iter()
        .filter(is_usable_reference)
        .collect();
    if reference_cache.is_empty() {
        TieredFetchOutcome {
            channel: PricingSourceChannel::Bundled,
            entries: Vec::new(),
            rate,
            catalog_version: "bundled".to_string(),
            downgraded: true,
            warning: Some(bundled_warning),
        }
    } else {
        TieredFetchOutcome {
            channel: PricingSourceChannel::Cache,
            entries: reference_cache,
            rate,
            catalog_version: format!("cache-{}", chrono::Utc::now().format("%Y-%m-%d")),
            downgraded: true,
            warning: Some(cache_warning),
        }
    }
}

/// 分层抓取内核：远端探测由 `remote` 提供（测试可注入离线实现，确定性覆盖兜底链路）。
fn fetch_tiered_pricing_catalog_inner<Remote>(
    rate: f64,
    cached_entries: Vec<RemoteReferenceEntry>,
    remote: Remote,
) -> TieredFetchOutcome
where
    Remote: FnOnce() -> Option<TieredFetchOutcome>,
{
    match remote() {
        Some(outcome) => outcome,
        None => {
            let cache_count = cached_entries
                .iter()
                .filter(|entry| is_usable_reference(entry))
                .count();
            downgraded_outcome(
                rate,
                cached_entries,
                format!("远端价格渠道均不可达，已降级使用本地缓存的 {cache_count} 条参考价格"),
                "远端价格渠道均不可达，且本地无可用缓存，已降级使用内置价格目录".to_string(),
            )
        }
    }
}

/// Fetches the pricing catalog for the resolved [`PricingCatalogSource`].
///
/// Default sources follow the built-in LiteLLM -> OpenRouter -> Cache -> Bundled
/// fallback chain. Custom sources fetch strictly from the configured target and
/// degrade directly to that source's scoped cache or the bundled seed without
/// silently falling back to third-party mirrors.
pub fn fetch_pricing_catalog_for_source(
    source: &PricingCatalogSource,
    rate: f64,
    cached_entries: Vec<RemoteReferenceEntry>,
) -> TieredFetchOutcome {
    if source.is_default() {
        return fetch_tiered_pricing_catalog_inner(rate, cached_entries, || {
            fetch_remote_catalog(rate)
        });
    }

    match fetch_custom_catalog(&source.source, rate) {
        Ok(outcome) => outcome,
        Err(reason) => {
            let cache_count = cached_entries
                .iter()
                .filter(|entry| is_usable_reference(entry))
                .count();
            downgraded_outcome(
                rate,
                cached_entries,
                format!(
                    "自定义价格源拉取失败（{reason}），已降级使用本地缓存的 {cache_count} 条参考价格"
                ),
                format!("自定义价格源拉取失败（{reason}），且本地无可用缓存，已降级使用内置价格目录"),
            )
        }
    }
}

/// Executes the fallback chain:
/// 1. Primary remote: LiteLLM
/// 2. Secondary remote: OpenRouter
/// 3. Local JSON cache (passed in, filtered to pure reference rows)
/// 4. Bundled seed catalog (handled by the resolver, returns no raw entries)
pub fn fetch_tiered_pricing_catalog(
    rate: f64,
    cached_entries: Vec<RemoteReferenceEntry>,
) -> TieredFetchOutcome {
    fetch_pricing_catalog_for_source(&PricingCatalogSource::default(), rate, cached_entries)
}

/// Default exchange rate used when no live rate is available.
pub fn default_rate() -> f64 {
    DEFAULT_USD_TO_CNY_RATE
}

#[cfg(test)]
#[path = "pricing_fetcher_tests.rs"]
mod tests;
