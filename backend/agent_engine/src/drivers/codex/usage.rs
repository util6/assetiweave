//! Codex rate-limit snapshots, per-turn token usage and limit classification.

use chrono::{DateTime, TimeZone, Utc};
use serde::Deserialize;

use agent_contracts::{
    ProviderError, TurnUsage, TurnUsageStatus, UsageLimitWindow, UsageLimitsSnapshot,
    UsageWindowKind,
};

const SESSION_MINS: u32 = 5 * 60;
const WEEK_MINS: u32 = 7 * 24 * 60;
const MONTH_MINS: u32 = 30 * 24 * 60;

/// One rolling Codex allowance window as reported by the App Server.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CodexRateLimitWindow {
    #[serde(default, alias = "used_percent")]
    pub used_percent: f64,
    #[serde(default, alias = "resets_at")]
    pub resets_at: Option<i64>,
    #[serde(default, alias = "window_duration_mins")]
    pub window_duration_mins: Option<u32>,
}

/// Optional monthly credit allowance.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CodexIndividualLimit {
    #[serde(default, alias = "remaining_percent")]
    pub remaining_percent: f64,
    #[serde(default, alias = "resets_at")]
    pub resets_at: Option<i64>,
}

/// Codex rate-limit snapshot for one account.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CodexRateLimits {
    #[serde(default, alias = "limit_id")]
    pub limit_id: Option<String>,
    #[serde(default, alias = "plan_type")]
    pub plan_type: Option<String>,
    #[serde(default, alias = "rate_limit_reached_type")]
    pub rate_limit_reached_type: Option<String>,
    #[serde(default)]
    pub primary: Option<CodexRateLimitWindow>,
    #[serde(default)]
    pub secondary: Option<CodexRateLimitWindow>,
    #[serde(default, alias = "individual_limit")]
    pub individual_limit: Option<CodexIndividualLimit>,
}

fn epoch_seconds(value: Option<i64>) -> Option<DateTime<Utc>> {
    let seconds = value.filter(|value| *value > 0)?;
    Utc.timestamp_opt(seconds, 0).single()
}

fn kind_for_duration(minutes: u32) -> UsageWindowKind {
    if minutes >= MONTH_MINS {
        UsageWindowKind::Monthly
    } else if minutes >= WEEK_MINS {
        UsageWindowKind::Weekly
    } else {
        UsageWindowKind::Session
    }
}

fn label_for_kind(kind: UsageWindowKind) -> &'static str {
    match kind {
        UsageWindowKind::Session => "Session",
        UsageWindowKind::Weekly => "Weekly",
        UsageWindowKind::Monthly => "Monthly",
        UsageWindowKind::Other => "Other",
    }
}

fn push_window(
    windows: &mut Vec<UsageLimitWindow>,
    id: &str,
    window: &CodexRateLimitWindow,
    fallback_mins: u32,
) {
    if !window.used_percent.is_finite() {
        return;
    }
    let duration = window.window_duration_mins.unwrap_or(fallback_mins);
    let kind = kind_for_duration(duration);
    windows.push(UsageLimitWindow {
        id: id.to_string(),
        kind,
        label: label_for_kind(kind).to_string(),
        model_ids: Vec::new(),
        used_percent: window.used_percent.clamp(0.0, 100.0),
        resets_at: epoch_seconds(window.resets_at),
        window_duration_mins: Some(duration),
    });
}

/// Converts a Codex rate-limit snapshot into the shared usage-limit contract.
pub fn codex_usage_limits(
    limits: &CodexRateLimits,
    checked_at: DateTime<Utc>,
) -> UsageLimitsSnapshot {
    let monthly_plan = matches!(limits.plan_type.as_deref(), Some("free") | Some("go"));
    let mut windows = Vec::new();
    if let Some(primary) = limits.primary.as_ref() {
        push_window(
            &mut windows,
            "primary",
            primary,
            if monthly_plan {
                MONTH_MINS
            } else {
                SESSION_MINS
            },
        );
    }
    if let Some(secondary) = limits.secondary.as_ref() {
        push_window(&mut windows, "secondary", secondary, WEEK_MINS);
    }
    if let Some(individual) = limits.individual_limit.as_ref() {
        if individual.remaining_percent.is_finite() {
            windows.push(UsageLimitWindow {
                id: "individual".to_string(),
                kind: UsageWindowKind::Monthly,
                label: "Monthly credit limit".to_string(),
                model_ids: Vec::new(),
                used_percent: (100.0 - individual.remaining_percent).clamp(0.0, 100.0),
                resets_at: epoch_seconds(individual.resets_at),
                window_duration_mins: None,
            });
        }
    }
    UsageLimitsSnapshot {
        checked_at,
        windows,
        zero_spend_cap: Some(limits.secondary.is_none()),
        unavailable_reason: None,
        unavailable_message: None,
        plan_label: limits
            .plan_type
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string),
    }
}

/// Weekly allowance contributed to a pooled multi-account view.
///
/// Codex reports no secondary window for plans without a weekly quota; those accounts contribute
/// zero instead of inheriting another account's weekly window.
pub fn pooled_weekly_used_percent(limits: &CodexRateLimits) -> f64 {
    limits
        .secondary
        .as_ref()
        .filter(|window| window.used_percent.is_finite())
        .map(|window| window.used_percent.clamp(0.0, 100.0))
        .unwrap_or(0.0)
}

/// Per-turn token usage derived from Codex's cumulative thread totals.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CodexTurnUsageAccumulator {
    baseline: Option<CodexTokenTotals>,
    observed: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct CodexTokenTotals {
    input: u64,
    cached_input: u64,
    cache_creation: u64,
    output: u64,
    reasoning: u64,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CodexTokenUsageBreakdown {
    #[serde(default, alias = "input_tokens")]
    pub input_tokens: u64,
    #[serde(default, alias = "cached_input_tokens")]
    pub cached_input_tokens: u64,
    #[serde(default, alias = "cache_write_input_tokens")]
    pub cache_write_input_tokens: Option<u64>,
    #[serde(default, alias = "output_tokens")]
    pub output_tokens: u64,
    #[serde(default, alias = "reasoning_output_tokens")]
    pub reasoning_output_tokens: u64,
}

impl CodexTokenUsageBreakdown {
    fn totals(&self) -> CodexTokenTotals {
        CodexTokenTotals {
            input: self.input_tokens,
            cached_input: self.cached_input_tokens,
            cache_creation: self.cache_write_input_tokens.unwrap_or(0),
            output: self.output_tokens,
            reasoning: self.reasoning_output_tokens,
        }
    }
}

/// Token usage carried by one `thread/tokenUsage/updated` notification.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CodexTokenUsage {
    #[serde(default)]
    pub total: CodexTokenUsageBreakdown,
    #[serde(default)]
    pub last: CodexTokenUsageBreakdown,
}

fn delta(previous: CodexTokenTotals, current: CodexTokenTotals) -> Option<CodexTokenTotals> {
    if current.input < previous.input
        || current.cached_input < previous.cached_input
        || current.output < previous.output
        || current.reasoning < previous.reasoning
    {
        return None;
    }
    Some(CodexTokenTotals {
        input: current.input - previous.input,
        cached_input: current.cached_input - previous.cached_input,
        cache_creation: current
            .cache_creation
            .saturating_sub(previous.cache_creation),
        output: current.output - previous.output,
        reasoning: current.reasoning - previous.reasoning,
    })
}

impl CodexTurnUsageAccumulator {
    /// Accumulates one cumulative notification and returns the current turn delta.
    ///
    /// `total` is thread-wide: the first notification after a turn starts becomes the baseline,
    /// and later ones report only that turn's growth. A counter that goes backwards falls back to
    /// the notification's `last` breakdown instead of underflowing.
    pub fn observe(&mut self, usage: &CodexTokenUsage) -> TurnUsage {
        let current = usage.total.totals();
        let delta = match self.baseline {
            Some(previous) => match delta(previous, current) {
                Some(value) => value,
                None => usage.last.totals(),
            },
            None if self.observed => usage.last.totals(),
            None => CodexTokenTotals::default(),
        };
        self.baseline = Some(current);
        self.observed = true;
        TurnUsage {
            input_tokens: delta.input,
            cached_input_tokens: delta.cached_input,
            cache_creation_tokens: delta.cache_creation,
            reasoning_tokens: delta.reasoning,
            output_tokens: delta.output,
            cost_usd: None,
            currency: None,
            usage_status: TurnUsageStatus::Complete,
            has_subagents: false,
            models: Vec::new(),
        }
    }

    /// Final usage for a turn, marked unavailable when nothing was ever observed.
    pub fn finish(&self) -> TurnUsage {
        if self.observed {
            TurnUsage {
                usage_status: TurnUsageStatus::Complete,
                ..TurnUsage::default()
            }
        } else {
            TurnUsage::default()
        }
    }
}

const USAGE_LIMIT_MARKERS: [&str; 6] = [
    "usage limit",
    "usage_limit",
    "rate limit",
    "rate_limit",
    "quota exceeded",
    "429",
];

/// Classifies a Codex turn error as a structured [`ProviderError::UsageLimit`] when applicable.
pub fn classify_codex_turn_error(
    message: Option<&str>,
    error_info: Option<&str>,
    resets_at: Option<DateTime<Utc>>,
) -> Option<ProviderError> {
    let info_limit = error_info
        .map(|info| info.to_ascii_lowercase())
        .is_some_and(|info| info.contains("usagelimit") || info.contains("usage_limit"));
    let message_lower = message.unwrap_or_default().to_ascii_lowercase();
    let message_limit = USAGE_LIMIT_MARKERS
        .iter()
        .any(|marker| message_lower.contains(marker));
    if !info_limit && !message_limit {
        return None;
    }
    Some(ProviderError::UsageLimit {
        resets_at,
        message: message.unwrap_or("Codex usage limit reached.").to_string(),
        code: error_info.map(|info| info.to_string()),
        verification_url: None,
    })
}

#[cfg(test)]
#[path = "usage_tests.rs"]
mod tests;
