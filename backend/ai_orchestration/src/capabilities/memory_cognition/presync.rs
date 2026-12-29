//! Non-blocking incremental local conversation presync seam before `memory.cognition` runs.

use std::time::Duration;

use asset_core::contracts::AppError;
use conversations::{ConversationSyncMode, ConversationSyncParams};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::engine::CapabilityExecContext;

const PRESYNC_TIMEOUT_ENV: &str = "ASSETIWEAVE_MEMORY_PRESYNC_TIMEOUT_MS";
const DEFAULT_PRESYNC_TIMEOUT_MS: u64 = 10_000;
const WARNING_MAX_CHARS: usize = 200;

/// Non-blocking summary of the pre-run incremental local conversation sync.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryPresyncOutcome {
    /// One of `ok | empty | partial | failed | skipped`.
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

impl MemoryPresyncOutcome {
    pub fn skipped() -> Self {
        Self {
            status: "skipped".to_string(),
            warning: None,
        }
    }
}

// Explicit host env boundary for presync timeout tuning.
#[allow(clippy::disallowed_methods)]
pub(crate) fn presync_budget() -> Duration {
    presync_budget_from(std::env::var(PRESYNC_TIMEOUT_ENV).ok().as_deref())
}

pub(crate) fn presync_budget_from(raw: Option<&str>) -> Duration {
    let millis = raw
        .and_then(|value| value.trim().parse::<u64>().ok())
        .unwrap_or(DEFAULT_PRESYNC_TIMEOUT_MS);
    Duration::from_millis(millis)
}

/// Runs an incremental local session presync with a hard wall-clock budget.
/// Never returns `Err`: failures and timeouts fold into `failed` / `partial` with a warning.
pub async fn run_memory_presync(
    ctx: &CapabilityExecContext,
    no_sync: bool,
) -> MemoryPresyncOutcome {
    if no_sync {
        return MemoryPresyncOutcome::skipped();
    }
    let budget = presync_budget();
    run_memory_presync_with_budget(ctx, budget).await
}

pub(crate) async fn run_memory_presync_with_budget(
    ctx: &CapabilityExecContext,
    budget: Duration,
) -> MemoryPresyncOutcome {
    let params = ConversationSyncParams {
        source_id: None,
        adapter_id: None,
        record_kind: Some("session".to_string()),
        mode: ConversationSyncMode::Incremental,
        dry_run: false,
    };
    let budget_ms = u64::try_from(budget.as_millis()).unwrap_or(u64::MAX);
    match ctx
        .conversations()
        .sync_conversations_for_presync_with_budget(params, budget)
        .await
    {
        Ok(value) => classify_presync_result(&value, budget_ms),
        Err(error) => classify_presync_error(&error, budget_ms),
    }
}

pub(crate) fn classify_presync_result(value: &Value, budget_ms: u64) -> MemoryPresyncOutcome {
    let outcome_code = value
        .get("outcome")
        .and_then(Value::as_str)
        .unwrap_or("ran");
    if outcome_code != "ran" {
        return MemoryPresyncOutcome {
            status: "empty".to_string(),
            warning: None,
        };
    }

    let results = array_of(value, "results");
    let errors = array_of(value, "errors");
    let skipped = array_of(value, "skippedPlugins");
    let unavailable_plugins: Vec<&Value> = skipped
        .into_iter()
        .filter(|plugin| field(plugin, "reason") != Some("plugin_disabled"))
        .collect();

    if errors.iter().any(|error| is_cancellation(error)) {
        return MemoryPresyncOutcome {
            status: "failed".to_string(),
            warning: Some(single_line_warning(&format!(
                "conversation presync timed out after {budget_ms}ms ({})",
                describe_failures(&errors, &unavailable_plugins)
            ))),
        };
    }
    if results.is_empty() && !errors.is_empty() {
        return MemoryPresyncOutcome {
            status: "failed".to_string(),
            warning: Some(single_line_warning(&format!(
                "conversation presync failed: {}",
                describe_failures(&errors, &unavailable_plugins)
            ))),
        };
    }
    if !results.is_empty() && (!errors.is_empty() || !unavailable_plugins.is_empty()) {
        return MemoryPresyncOutcome {
            status: "partial".to_string(),
            warning: Some(single_line_warning(&format!(
                "conversation presync incomplete: {}",
                describe_failures(&errors, &unavailable_plugins)
            ))),
        };
    }
    MemoryPresyncOutcome {
        status: "ok".to_string(),
        warning: None,
    }
}

pub(crate) fn classify_presync_error(error: &AppError, budget_ms: u64) -> MemoryPresyncOutcome {
    let warning = match error {
        AppError::Timeout(_) | AppError::Cancelled(_) => {
            format!("conversation presync timed out after {budget_ms}ms; using cached sessions")
        }
        other => format!("conversation presync failed: {other}"),
    };
    MemoryPresyncOutcome {
        status: "failed".to_string(),
        warning: Some(single_line_warning(&warning)),
    }
}

fn is_cancellation(error: &Value) -> bool {
    field(error, "message").is_some_and(|message| {
        let lowered = message.to_ascii_lowercase();
        lowered.contains("cancel") || lowered.contains("timed out") || lowered.contains("budget")
    })
}

fn array_of<'a>(value: &'a Value, key: &str) -> Vec<&'a Value> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(|items| items.iter().collect())
        .unwrap_or_default()
}

fn describe_failures(errors: &[&Value], skipped: &[&Value]) -> String {
    let mut parts = Vec::new();
    for error in errors {
        let adapter = field(error, "adapter_id")
            .or_else(|| field(error, "source_id"))
            .unwrap_or("unknown adapter");
        let message = field(error, "message").unwrap_or("unknown error");
        parts.push(format!("{adapter} ({message})"));
    }
    for plugin in skipped {
        let plugin_id = field(plugin, "pluginId")
            .or_else(|| field(plugin, "plugin_id"))
            .unwrap_or("unknown plugin");
        let reason = field(plugin, "reason").unwrap_or("skipped");
        parts.push(format!("plugin {plugin_id} ({reason})"));
    }
    if parts.is_empty() {
        "no detail reported".to_string()
    } else {
        parts.join("; ")
    }
}

fn field<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

fn single_line_warning(text: &str) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = collapsed.chars();
    let head: String = chars.by_ref().take(WARNING_MAX_CHARS).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

#[cfg(test)]
#[path = "presync_tests.rs"]
mod tests;
