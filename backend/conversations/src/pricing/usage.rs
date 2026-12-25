use super::model_tags::ModelTagDefinitionDto;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// 单轮（或折叠后的宿主席位）Token 用量事实。
///
/// 适配器在 `read_session` 的每一轮里以**长键名**给出（`input_tokens` 等），
/// Rust 反序列化后再由 [`TurnUsage::encode_json`] 压成 `conversation_turns.usage_json`
/// 的紧凑短键。含 `f64` 费用，故只能派生 `PartialEq`。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TurnUsage {
    #[serde(default)]
    pub input_tokens: i64,
    #[serde(default)]
    pub cache_read_tokens: i64,
    #[serde(default)]
    pub cache_write_tokens: i64,
    #[serde(default)]
    pub reasoning_tokens: i64,
    #[serde(default)]
    pub output_tokens: i64,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default, alias = "cost")]
    pub host_reported_cost: Option<f64>,
    #[serde(default, alias = "currency")]
    pub host_reported_currency: Option<String>,
}

impl TurnUsage {
    /// 五项 Token 之和。负值按 0 计：宿主异常数据不得把总量拉回 0 以下。
    pub fn total_tokens(&self) -> i64 {
        [
            self.input_tokens,
            self.cache_read_tokens,
            self.cache_write_tokens,
            self.reasoning_tokens,
            self.output_tokens,
        ]
        .into_iter()
        .map(|value| value.max(0))
        .sum()
    }

    /// 是否存在可入库的 Token 用量（五项和 > 0）。
    pub fn has_tokens(&self) -> bool {
        self.total_tokens() > 0
    }

    /// 把 Token 与宿主上报费用并入自身（空轮次归并 / 续接轮折叠共用）。
    ///
    /// `self` 是宿主轮：`provider` 永远保留宿主值，不从被并轮次反向覆盖。
    pub fn merge_from(&mut self, other: &TurnUsage) {
        self.input_tokens = self.input_tokens.saturating_add(other.input_tokens.max(0));
        self.cache_read_tokens = self
            .cache_read_tokens
            .saturating_add(other.cache_read_tokens.max(0));
        self.cache_write_tokens = self
            .cache_write_tokens
            .saturating_add(other.cache_write_tokens.max(0));
        self.reasoning_tokens = self
            .reasoning_tokens
            .saturating_add(other.reasoning_tokens.max(0));
        self.output_tokens = self
            .output_tokens
            .saturating_add(other.output_tokens.max(0));

        let Some(other_cost) = other.host_reported_cost.filter(|cost| *cost > 0.0) else {
            return;
        };
        match self.host_reported_cost {
            None => {
                self.host_reported_cost = Some(other_cost);
                self.host_reported_currency = other.host_reported_currency.clone();
            }
            Some(current) => {
                if currency_key(self.host_reported_currency.as_deref())
                    == currency_key(other.host_reported_currency.as_deref())
                {
                    self.host_reported_cost = Some(current + other_cost);
                } else {
                    // 币种不一致时无法相加：丢弃费用，保留已合并的 Token。
                    self.host_reported_cost = None;
                    self.host_reported_currency = None;
                }
            }
        }
    }

    /// 压成 `usage_json` 的紧凑短键；无 Token 用量时返回 `None`（整列写 NULL）。
    pub fn encode_json(&self) -> Option<String> {
        if !self.has_tokens() {
            if self.host_reported_cost.is_some_and(|cost| cost > 0.0) {
                tracing::warn!(
                    provider = self.provider.as_deref().unwrap_or(""),
                    cost = self.host_reported_cost.unwrap_or_default(),
                    "turn usage has host-reported cost but zero tokens; persisting NULL"
                );
            }
            return None;
        }
        let mut value = serde_json::Map::new();
        value.insert(
            "in".to_string(),
            serde_json::json!(self.input_tokens.max(0)),
        );
        value.insert(
            "cr".to_string(),
            serde_json::json!(self.cache_read_tokens.max(0)),
        );
        value.insert(
            "cw".to_string(),
            serde_json::json!(self.cache_write_tokens.max(0)),
        );
        value.insert(
            "re".to_string(),
            serde_json::json!(self.reasoning_tokens.max(0)),
        );
        value.insert(
            "out".to_string(),
            serde_json::json!(self.output_tokens.max(0)),
        );
        if let Some(provider) = self
            .provider
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            value.insert("p".to_string(), serde_json::json!(provider));
        }
        if let Some(cost) = self.host_reported_cost.filter(|cost| *cost > 0.0) {
            value.insert("hc".to_string(), serde_json::json!(cost));
            let currency = self
                .host_reported_currency
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .unwrap_or("USD");
            value.insert("hcur".to_string(), serde_json::json!(currency));
        }
        serde_json::to_string(&serde_json::Value::Object(value)).ok()
    }

    /// 从紧凑短键解码；非法 JSON、空对象或全零用量返回 `None`，未知键一律忽略。
    pub fn decode_json(raw: &str) -> Option<Self> {
        let value: serde_json::Value = serde_json::from_str(raw).ok()?;
        let map = value.as_object()?;
        let usage = Self {
            input_tokens: int_field(map, "in"),
            cache_read_tokens: int_field(map, "cr"),
            cache_write_tokens: int_field(map, "cw"),
            reasoning_tokens: int_field(map, "re"),
            output_tokens: int_field(map, "out"),
            provider: string_field(map, "p"),
            host_reported_cost: map
                .get("hc")
                .and_then(serde_json::Value::as_f64)
                .filter(|cost| *cost > 0.0),
            host_reported_currency: string_field(map, "hcur"),
        };
        // 与 `encode_json` 对齐：没有 Token 的轮次是 NULL，不能从 JSON 复活。
        usage.has_tokens().then_some(usage)
    }
}

fn int_field(map: &serde_json::Map<String, serde_json::Value>, key: &str) -> i64 {
    let Some(value) = map.get(key) else {
        return 0;
    };
    value
        .as_i64()
        .or_else(|| value.as_f64().map(|number| number as i64))
        .unwrap_or(0)
        .max(0)
}

fn string_field(map: &serde_json::Map<String, serde_json::Value>, key: &str) -> Option<String> {
    map.get(key)
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn currency_key(raw: Option<&str>) -> String {
    raw.map(str::trim).unwrap_or("").to_ascii_uppercase()
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CurrencyCostDto {
    pub currency: String,
    pub amount: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UsageDailyTrendBucketDto {
    pub date: String,
    pub total_tokens: i64,
    pub requests_count: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_tokens: i64,
    pub costs_by_currency: Vec<CurrencyCostDto>,
    #[serde(default)]
    pub api_costs_by_currency: Vec<CurrencyCostDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UsageModelBreakdownDto {
    pub model: String,
    pub provider: String,
    pub requests_count: i64,
    pub total_tokens: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub reasoning_tokens: i64,
    pub cache_tokens: i64,
    pub cost: Option<f64>,
    #[serde(default)]
    pub api_cost: Option<f64>,
    pub currency: String,
    pub cost_basis: String,
    #[serde(default)]
    pub api_cost_basis: String,
    #[serde(default)]
    pub unit_price_per_million: Option<f64>,
    #[serde(default)]
    pub api_unit_price_per_million: Option<f64>,
    #[serde(default)]
    pub raw_models: Vec<String>,
    #[serde(default)]
    pub matched_model_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ModelPricingSyncResultDto {
    pub channel_used: String,
    pub models_count: usize,
    pub exchange_rate: f64,
    pub catalog_version: String,
    pub updated_at: String,
    /// 所有远端渠道均不可达、回落到本地缓存或内置目录时为 true。
    #[serde(default)]
    pub downgraded: bool,
    /// 降级原因说明，供任务详情/前端提示展示。
    #[serde(default)]
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ModelPricingStatusDto {
    #[serde(default)]
    pub local_models_count: usize,
    #[serde(default)]
    pub raw_models_count: usize,
    #[serde(default)]
    pub base_models_count: usize,
    pub exchange_rate: f64,
    pub active_channel: String,
    pub catalog_version: String,
    pub last_updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModelPricingSourceDto {
    pub source: String,
    pub origin: String,
    pub default_source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RawModelBindingEntryDto {
    pub provider: String,
    pub raw_model: String,
    #[serde(default)]
    pub matched_model_id: Option<String>,
    pub match_source: String,
    #[serde(default)]
    pub is_ignored: bool,
    #[serde(default)]
    pub is_manual_rebind: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BaseModelEntryDto {
    pub base_model_id: String,
    pub provider: String,
    #[serde(default)]
    pub raw_models: Vec<String>,
    pub currency: String,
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
    pub raw_output_per_million: Option<f64>,
    #[serde(default)]
    pub has_custom_price: bool,
    #[serde(default)]
    pub has_api_price: bool,
    #[serde(default)]
    pub custom_currency: Option<String>,
    #[serde(default)]
    pub custom_input_per_million: Option<f64>,
    #[serde(default)]
    pub custom_cache_read_per_million: Option<f64>,
    #[serde(default)]
    pub custom_cache_write_per_million: Option<f64>,
    #[serde(default)]
    pub custom_reasoning_per_million: Option<f64>,
    #[serde(default)]
    pub custom_output_per_million: Option<f64>,
    #[serde(default)]
    pub api_raw_currency: Option<String>,
    #[serde(default)]
    pub api_raw_input_per_million: Option<f64>,
    #[serde(default)]
    pub api_raw_cache_read_per_million: Option<f64>,
    #[serde(default)]
    pub api_raw_cache_write_per_million: Option<f64>,
    #[serde(default)]
    pub api_raw_reasoning_per_million: Option<f64>,
    #[serde(default)]
    pub api_raw_output_per_million: Option<f64>,
    #[serde(default)]
    pub tag_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FillCustomPricesResultDto {
    pub filled_count: usize,
    pub status: ModelPricingStatusDto,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ModelPriceEntryDto {
    pub provider: String,
    pub model_patterns: Vec<String>,
    pub currency: String,
    pub input_per_million: f64,
    pub cache_read_per_million: f64,
    pub cache_write_per_million: f64,
    pub output_per_million: f64,
    pub reasoning_per_million: f64,
    pub raw_currency: Option<String>,
    pub raw_input_per_million: Option<f64>,
    pub raw_output_per_million: Option<f64>,
    #[serde(default)]
    pub raw_model: String,
    #[serde(default)]
    pub matched_model_id: Option<String>,
    #[serde(default)]
    pub match_source: String,
    #[serde(default)]
    pub has_custom_price: bool,
    #[serde(default)]
    pub is_ignored: bool,
    #[serde(default)]
    pub is_manual_rebind: bool,
    #[serde(default)]
    pub tag_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ModelPricingCatalogDto {
    pub catalog_version: String,
    pub updated_at: String,
    pub usd_to_cny_rate: f64,
    pub active_channel: String,
    /// 仅包含本地已用/已配置过的底座模型，绝不携带全网参考库列表。
    #[serde(default)]
    pub local_models: Vec<ModelPriceEntryDto>,
    #[serde(default)]
    pub raw_models: Vec<RawModelBindingEntryDto>,
    #[serde(default)]
    pub base_models: Vec<BaseModelEntryDto>,
    #[serde(default)]
    pub model_tags: Vec<ModelTagDefinitionDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UsageSourceBreakdownDto {
    pub adapter_id: String,
    #[serde(default)]
    pub app_kind: String,
    pub source_id: String,
    pub source_name: String,
    pub app_name: String,
    pub requests_count: i64,
    pub total_tokens: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_tokens: i64,
    pub costs_by_currency: Vec<CurrencyCostDto>,
    #[serde(default)]
    pub api_costs_by_currency: Vec<CurrencyCostDto>,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UsageProjectBreakdownDto {
    pub project_path: String,
    pub display_name: String,
    pub is_unassigned: bool,
    pub requests_count: i64,
    pub total_tokens: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_tokens: i64,
    pub costs_by_currency: Vec<CurrencyCostDto>,
    #[serde(default)]
    pub api_costs_by_currency: Vec<CurrencyCostDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UsageDateBreakdownDto {
    pub date: String,
    pub requests_count: i64,
    pub total_tokens: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_tokens: i64,
    pub costs_by_currency: Vec<CurrencyCostDto>,
    #[serde(default)]
    pub api_costs_by_currency: Vec<CurrencyCostDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UsageHeroOverviewDto {
    pub total_tokens: i64,
    pub total_input_tokens: i64,
    pub total_output_tokens: i64,
    pub cache_read_tokens: i64,
    pub cache_write_tokens: i64,
    pub reasoning_tokens: i64,
    pub requests_count: i64,
    pub costs_by_currency: Vec<CurrencyCostDto>,
    #[serde(default)]
    pub api_costs_by_currency: Vec<CurrencyCostDto>,
    pub cost_covered_tokens: i64,
    pub cost_coverage_ratio: f64,
    pub cost_covered_requests: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UsageDashboardDto {
    pub hero: UsageHeroOverviewDto,
    pub daily_trend: Vec<UsageDailyTrendBucketDto>,
    pub models: Vec<UsageModelBreakdownDto>,
    pub sources: Vec<UsageSourceBreakdownDto>,
    pub projects: Vec<UsageProjectBreakdownDto>,
    pub dates: Vec<UsageDateBreakdownDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct UsageDashboardFilter {
    #[serde(default)]
    pub time_range: Option<String>,
    #[serde(default)]
    pub start_date: Option<String>,
    #[serde(default)]
    pub end_date: Option<String>,
    #[serde(default)]
    pub adapter_id: Option<String>,
    #[serde(default)]
    pub source_id: Option<String>,
    #[serde(default)]
    pub project_path: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub timezone_offset_minutes: Option<i32>,
}

#[cfg(test)]
#[path = "usage_tests.rs"]
mod tests;
