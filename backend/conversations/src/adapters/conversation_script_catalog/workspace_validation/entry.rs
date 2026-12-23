//! 升级条目的统一数据结构（#322）。
//!
//! `upgraded[]` / `registered[]` 的每一项都携带同一组规范字段，CLI 与桌面端无需
//! 按来源分支渲染；顶层 `summary` 直接由这些条目聚合。

use serde_json::{json, Value};
use std::path::PathBuf;

use super::*;

/// 单条升级/安装结果。
pub struct WorkspaceEntry {
    pub decision: AdapterUpgradeDecision,
    pub package_id: String,
    pub adapter_id: String,
    pub version: String,
    pub previous_version: Option<String>,
    pub activated_version: Option<String>,
    pub content_hash: String,
    pub activated_hash: Option<String>,
    pub source_dir: PathBuf,
    pub managed_dir: PathBuf,
    pub snapshot_path: Option<PathBuf>,
    pub cleanup_warning: Option<String>,
    pub file_diff: Option<PackageFileDiff>,
    pub dry_run: bool,
}

impl WorkspaceEntry {
    pub fn into_value(self, extra: Vec<(&str, Value)>) -> Value {
        let status = if self.dry_run && self.decision.writes() {
            "preview"
        } else {
            self.decision.status()
        };
        let mut object = serde_json::Map::new();
        object.insert("adapter_id".to_string(), json!(self.adapter_id));
        object.insert("package_id".to_string(), json!(self.package_id));
        object.insert("status".to_string(), json!(status));
        object.insert(
            "upgraded".to_string(),
            json!(!self.dry_run && self.decision == AdapterUpgradeDecision::Upgrade),
        );
        object.insert(
            "installed".to_string(),
            json!(!self.dry_run && self.decision == AdapterUpgradeDecision::Install),
        );
        object.insert(
            "skipped".to_string(),
            json!(self.dry_run || !self.decision.writes()),
        );
        object.insert(
            "reason".to_string(),
            match self.decision {
                AdapterUpgradeDecision::Unchanged => json!("unchanged"),
                AdapterUpgradeDecision::VersionNotIncremented => json!("version_not_incremented"),
                AdapterUpgradeDecision::Downgrade => json!("version_downgrade"),
                _ => Value::Null,
            },
        );
        object.insert("version".to_string(), json!(self.version));
        object.insert("previous_version".to_string(), json!(self.previous_version));
        object.insert(
            "activated_version".to_string(),
            json!(self.activated_version),
        );
        object.insert("content_hash".to_string(), json!(self.content_hash));
        object.insert("activated_hash".to_string(), json!(self.activated_hash));
        object.insert(
            "source_dir".to_string(),
            json!(self.source_dir.to_string_lossy()),
        );
        object.insert(
            "managed_dir".to_string(),
            json!(self.managed_dir.to_string_lossy()),
        );
        object.insert("snapshot_path".to_string(), json!(self.snapshot_path));
        object.insert("cleanup_warning".to_string(), json!(self.cleanup_warning));
        object.insert("file_diff".to_string(), json!(self.file_diff));
        object.insert("dry_run".to_string(), json!(self.dry_run));
        for (key, value) in extra {
            object.insert(key.to_string(), value);
        }
        Value::Object(object)
    }
}

/// 该条目是否真的改动了受管运行目录（新装或升级）。
#[allow(dead_code)]
pub fn item_changed_workspace(item: &Value) -> bool {
    item.get("upgraded").and_then(Value::as_bool) == Some(true)
        || item.get("installed").and_then(Value::as_bool) == Some(true)
}

/// 顶层 `summary`：统一条目的分类统计。
pub fn summarize_workspace_items(items: &[Value]) -> Value {
    let count = |key: &str| {
        items
            .iter()
            .filter(|item| item.get(key).and_then(Value::as_bool) == Some(true))
            .count()
    };
    let unchanged = items
        .iter()
        .filter(|item| item.get("reason").and_then(Value::as_str) == Some("unchanged"))
        .count();
    json!({
        "total": items.len(),
        "upgraded": count("upgraded"),
        "installed": count("installed"),
        "unchanged": unchanged,
        "skipped": count("skipped"),
        "actionable": items.len().saturating_sub(unchanged),
    })
}
