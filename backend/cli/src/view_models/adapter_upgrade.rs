//! `conversation adapter upgrade` 的二态精简视图（#325）。
//!
//! 后端 `upgrade_conversation_adapter_workspace` 返回的每个条目都内嵌
//! `package` / `adapter` / `validation` / `preflight` 四个巨型对象，直接透传会
//! 淹没终端也撑爆脚本解析。本视图负责：
//!
//! - JSON 模式：只发射 `dry_run` / `developer` / `developer_synced` / `summary`
//!   / `upgraded[]`，并逐条剥离四个巨型对象，保留规范字段与结构化 `file_diff`；
//! - 人类模式：首行摘要 + 仅对变更/告警项画 5 列精简表，未变更项单行折叠。

use crate::render::core::{OutputContext, Renderable};
use crate::render::kit::{self, Tone};
use comfy_table::Cell;
use serde_json::{json, Value};
use std::io::{self, Write};

/// 必须在 JSON `upgraded[]` 条目里逐条剥离的巨型对象键。
const STRIPPED_ITEM_KEYS: [&str; 4] = ["package", "adapter", "validation", "preflight"];

#[derive(Debug, Clone)]
pub struct AdapterUpgradeViewModel {
    pub dry_run: bool,
    pub developer: bool,
    pub developer_synced: bool,
    /// 后端聚合的 6 项计数（`total/upgraded/installed/unchanged/skipped/actionable`）。
    pub summary: Value,
    /// 已剥离四个巨型对象的规范条目。
    pub items: Vec<Value>,
}

impl AdapterUpgradeViewModel {
    /// 由后端返回的原始 JSON 构造视图（不消费巨型对象）。
    pub fn from_value(value: &Value) -> Self {
        let dry_run = bool_field(value, "dry_run");
        let developer = bool_field(value, "developer");
        let developer_synced = bool_field(value, "developer_synced");
        let summary = value.get("summary").cloned().unwrap_or_else(|| json!({}));
        let items = value
            .get("upgraded")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(strip_item)
            .collect();
        Self {
            dry_run,
            developer,
            developer_synced,
            summary,
            items,
        }
    }

    fn summary_line(&self) -> String {
        let mut mode = if self.developer { "developer" } else { "user" }.to_string();
        if self.dry_run {
            mode.push_str(", dry-run");
        }
        let mut upgraded = 0usize;
        let mut installed = 0usize;
        let mut unchanged = 0usize;
        for item in &self.items {
            match status(item) {
                "upgraded" => upgraded += 1,
                "installed" => installed += 1,
                // dry-run 下会写盘的条目统一是 `preview` 状态：有旧版本算升级，
                // 无旧版本算首次安装，让摘要与真实结果同形。
                "preview" => {
                    if item
                        .get("previous_version")
                        .and_then(Value::as_str)
                        .is_some()
                    {
                        upgraded += 1;
                    } else {
                        installed += 1;
                    }
                }
                _ => {
                    if is_unchanged(item) {
                        unchanged += 1;
                    }
                }
            }
        }
        let mut parts = Vec::new();
        if upgraded > 0 {
            parts.push(format!("{upgraded} upgraded"));
        }
        if installed > 0 {
            parts.push(format!("{installed} installed"));
        }
        parts.push(format!("{unchanged} unchanged"));
        format!("Adapter upgrade ({mode}): {}", parts.join(", "))
    }
}

impl Renderable for AdapterUpgradeViewModel {
    fn render_human(&self, w: &mut dyn Write, ctx: &OutputContext) -> io::Result<()> {
        let hint = kit::hint_line("aiwc conversation adapter inspect <adapter-id>");

        if self.items.is_empty() {
            writeln!(w, "No conversation adapter packages were found to upgrade.")?;
            writeln!(w, "{hint}")?;
            return Ok(());
        }

        let notable: Vec<&Value> = self
            .items
            .iter()
            .filter(|item| !is_unchanged(item))
            .collect();
        if notable.is_empty() {
            writeln!(
                w,
                "All {} adapter(s) are already up to date.",
                self.items.len()
            )?;
            writeln!(w, "{hint}")?;
            return Ok(());
        }

        writeln!(w, "{}", self.summary_line())?;

        let mut table = kit::table(ctx);
        kit::header(
            &mut table,
            &["Adapter", "Status", "Version", "Hash", "Note"],
        );
        for item in &notable {
            table.add_row(vec![
                Cell::new(adapter_id(item)),
                kit::status_cell(status_text(item), status_tone(item)),
                Cell::new(version_display(item)),
                Cell::new(hash_display(item)),
                Cell::new(note_display(item)),
            ]);
        }
        writeln!(w, "{table}")?;

        let unchanged: Vec<String> = self
            .items
            .iter()
            .filter(|item| is_unchanged(item))
            .map(adapter_id)
            .collect();
        let folded = kit::folded_list("Unchanged", &unchanged);
        if !folded.is_empty() {
            writeln!(w, "{folded}")?;
        }

        writeln!(w, "{hint}")?;
        Ok(())
    }

    fn to_json_data(&self) -> Value {
        json!({
            "dry_run": self.dry_run,
            "developer": self.developer,
            "developer_synced": self.developer_synced,
            "summary": self.summary,
            "upgraded": self.items,
        })
    }
}

fn strip_item(mut item: Value) -> Value {
    if let Some(obj) = item.as_object_mut() {
        for key in STRIPPED_ITEM_KEYS {
            obj.remove(key);
        }
    }
    item
}

fn bool_field(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn status(item: &Value) -> &str {
    item.get("status").and_then(Value::as_str).unwrap_or("")
}

fn is_unchanged(item: &Value) -> bool {
    status(item) == "unchanged"
}

fn adapter_id(item: &Value) -> String {
    item.get("adapter_id")
        .and_then(Value::as_str)
        .unwrap_or("—")
        .to_string()
}

fn status_text(item: &Value) -> String {
    let raw = status(item);
    if raw.is_empty() {
        "—".to_string()
    } else {
        raw.replace('_', " ")
    }
}

fn status_tone(item: &Value) -> Tone {
    match status(item) {
        "upgraded" | "installed" => Tone::Ok,
        "preview" => Tone::Warn,
        "unchanged" => Tone::Neutral,
        "version_not_incremented" | "version_downgrade" => Tone::Error,
        _ => Tone::Neutral,
    }
}

fn version_display(item: &Value) -> String {
    let version = item
        .get("version")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .unwrap_or("—");
    match item
        .get("previous_version")
        .and_then(Value::as_str)
        .filter(|prev| !prev.is_empty() && *prev != version)
    {
        Some(previous) => format!("{previous} -> {version}"),
        None => version.to_string(),
    }
}

fn hash_display(item: &Value) -> String {
    item.get("activated_hash")
        .and_then(Value::as_str)
        .or_else(|| item.get("content_hash").and_then(Value::as_str))
        .filter(|hash| !hash.is_empty())
        .map(kit::short_hash)
        .unwrap_or_else(|| "—".to_string())
}

fn note_display(item: &Value) -> String {
    if let Some(warning) = item
        .get("cleanup_warning")
        .and_then(Value::as_str)
        .filter(|warning| !warning.is_empty())
    {
        return format!("cleanup warning: {warning}");
    }
    if let Some(reason) = item
        .get("reason")
        .and_then(Value::as_str)
        .filter(|reason| !reason.is_empty() && *reason != "unchanged")
    {
        return reason.replace('_', " ");
    }
    if let Some(diff) = item.get("file_diff").filter(|diff| !diff.is_null()) {
        let added = diff.get("added_count").and_then(Value::as_u64).unwrap_or(0);
        let modified = diff
            .get("modified_count")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let removed = diff
            .get("removed_count")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let total = added + modified + removed;
        if total > 0 {
            return format!("{total} file(s) changed (+{added} ~{modified} -{removed})");
        }
    }
    String::new()
}

#[cfg(test)]
#[path = "adapter_upgrade_tests.rs"]
mod tests;
