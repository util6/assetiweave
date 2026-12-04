//! #349: structured empty-run diagnostics for conversation sync.
//!
//! Sync used to report a millisecond "success" even when no plugin took part.
//! Every run is now classified into one of four outcomes and the plugins that
//! were skipped (disabled / unavailable) are surfaced at the plugin level, keyed
//! by the branded `com.assetiweave.*` package id rather than the adapter id.
//!
//! The classification reuses the existing `plugins.json` enablement logic and
//! the existing manifest-unavailable check — it never introduces a second
//! truth source for "is this plugin usable".

use super::conversation_plugin_enablement::{
    adapter_manifest_unavailable_reason, PluginEnablement,
};
use crate::backend::domain::ConversationAdapter;
use crate::backend::infrastructure::tasks::{TaskOutcome, TaskRuntime};
use serde_json::{json, Value};

/// Machine-readable outcome of one conversation sync run (#349).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SyncOutcome {
    /// At least one installed + enabled + available adapter could take part.
    Ran,
    /// No conversation adapter is installed on disk at all.
    NoInstalledPlugins,
    /// Adapters are installed but none is declared enabled in `plugins.json`.
    NoEnabledPlugins,
    /// Enabled adapters exist but every one is missing/corrupt on disk.
    EnabledPluginsUnavailable,
}

impl SyncOutcome {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Ran => "ran",
            Self::NoInstalledPlugins => "no_installed_plugins",
            Self::NoEnabledPlugins => "no_enabled_plugins",
            Self::EnabledPluginsUnavailable => "enabled_plugins_unavailable",
        }
    }

    /// Whether nothing could take part, i.e. the run must not be reported as a
    /// successful sync of zero sources (#349).
    pub(crate) fn is_empty_run(self) -> bool {
        !matches!(self, Self::Ran)
    }

    /// Human-readable reason shown in the task-center summary for empty runs.
    pub(crate) fn empty_run_summary(self) -> Option<&'static str> {
        match self {
            Self::Ran => None,
            Self::NoInstalledPlugins => Some("未安装任何对话插件，本次同步未执行，同步水位未推进"),
            Self::NoEnabledPlugins => {
                Some("已安装对话插件但均未在 plugins.json 中启用，本次同步未执行，同步水位未推进")
            }
            Self::EnabledPluginsUnavailable => {
                Some("已启用的对话插件均不可用（目录缺失或损坏），本次同步未执行，同步水位未推进")
            }
        }
    }
}

/// A plugin-level skip entry, keyed by the branded `com.assetiweave.*` package id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PluginSkipEntry {
    pub(crate) plugin_id: String,
    pub(crate) reason: String,
}

impl PluginSkipEntry {
    pub(crate) fn to_value(&self) -> Value {
        json!({ "pluginId": self.plugin_id, "reason": self.reason })
    }
}

/// Structured diagnostics for one sync run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SyncDiagnostics {
    pub(crate) outcome: SyncOutcome,
    pub(crate) skipped_plugins: Vec<PluginSkipEntry>,
}

impl SyncDiagnostics {
    pub(crate) fn skipped_plugins_value(&self) -> Value {
        Value::Array(
            self.skipped_plugins
                .iter()
                .map(PluginSkipEntry::to_value)
                .collect(),
        )
    }
}

/// Classify a run and collect the plugin-level skips.
///
/// `installed` is every adapter row known to the runtime; `source_skips` are the
/// per-source skip values the pipeline already produced (kept for the
/// source-level `skipped` array). Deduplicates by package id so one plugin with
/// several sources is listed once.
pub(crate) fn diagnose_sync<'a>(
    installed: impl IntoIterator<Item = &'a ConversationAdapter>,
    enablement: &PluginEnablement,
    source_skips: &[Value],
) -> SyncDiagnostics {
    let mut installed_count = 0usize;
    let mut enabled_count = 0usize;
    let mut available_count = 0usize;
    for adapter in installed {
        installed_count += 1;
        if !enablement.is_adapter_enabled(&adapter.id) {
            continue;
        }
        enabled_count += 1;
        if adapter_manifest_unavailable_reason(adapter).is_none() {
            available_count += 1;
        }
    }

    let outcome = if installed_count == 0 {
        SyncOutcome::NoInstalledPlugins
    } else if enabled_count == 0 {
        SyncOutcome::NoEnabledPlugins
    } else if available_count == 0 {
        SyncOutcome::EnabledPluginsUnavailable
    } else {
        SyncOutcome::Ran
    };

    SyncDiagnostics {
        outcome,
        skipped_plugins: plugin_skips_from_sources(enablement, source_skips),
    }
}

fn plugin_skips_from_sources(
    enablement: &PluginEnablement,
    source_skips: &[Value],
) -> Vec<PluginSkipEntry> {
    let mut seen = std::collections::BTreeSet::new();
    let mut entries = Vec::new();
    for skip in source_skips {
        let Some(adapter_id) = skip.get("adapter_id").and_then(Value::as_str) else {
            continue;
        };
        let Some(reason) = skip.get("reason").and_then(Value::as_str) else {
            continue;
        };
        let plugin_id = enablement.plugin_id_for_adapter(adapter_id);
        if seen.insert(plugin_id.clone()) {
            entries.push(PluginSkipEntry {
                plugin_id,
                reason: reason.to_string(),
            });
        }
    }
    entries
}

/// Apply the task-center outcome/summary for this run.
///
/// Empty runs never report "成功同步 0 个数据源": they carry the reason instead
/// (no cursor advance, nothing executed), while a real run keeps the existing
/// success / partial / failure summaries.
pub(crate) fn apply_sync_task_outcome(
    task_runtime: &TaskRuntime,
    task_id: &str,
    diagnostics: &SyncDiagnostics,
    result_count: usize,
    error_count: usize,
    session_failure_count: usize,
) {
    let total_failure_count = error_count + session_failure_count;
    if diagnostics.outcome.is_empty_run() {
        let summary = diagnostics
            .outcome
            .empty_run_summary()
            .unwrap_or("本次同步未执行")
            .to_string();
        let _ = task_runtime.set_outcome(task_id, TaskOutcome::Success, Some(summary), None);
        return;
    }
    if result_count > 0 && total_failure_count == 0 {
        let _ = task_runtime.set_outcome(
            task_id,
            TaskOutcome::Success,
            Some(format!("成功同步 {result_count} 个数据源")),
            None,
        );
    } else if result_count > 0 && total_failure_count > 0 {
        let mut notes = Vec::new();
        if error_count > 0 {
            notes.push(format!("{error_count} 个数据源异常"));
        }
        if session_failure_count > 0 {
            notes.push(format!("{session_failure_count} 个会话导入失败"));
        }
        let _ = task_runtime.set_outcome(
            task_id,
            TaskOutcome::PartialSuccess,
            Some(format!(
                "部分成功：{result_count} 个数据源处理完成，{}",
                notes.join("，")
            )),
            Some(format!("同步过程中出现异常：{}", notes.join("，"))),
        );
    } else if result_count == 0 && total_failure_count > 0 {
        let _ = task_runtime.set_outcome(
            task_id,
            TaskOutcome::Failure,
            None,
            Some(format!(
                "所有数据源同步均失败（{total_failure_count} 个错误）"
            )),
        );
    }
}

#[cfg(test)]
#[path = "conversation_sync_outcome_tests.rs"]
mod tests;
