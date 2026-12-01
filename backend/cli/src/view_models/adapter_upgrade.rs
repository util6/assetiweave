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
        let counts = self.summary_counts();
        let mut parts = Vec::new();
        if counts.upgraded > 0 {
            parts.push(format!("{} upgraded", counts.upgraded));
        }
        if counts.installed > 0 {
            parts.push(format!("{} installed", counts.installed));
        }
        parts.push(format!("{} unchanged", counts.unchanged));
        format!("Adapter upgrade ({mode}): {}", parts.join(", "))
    }

    /// 摘要计数：优先复用后端聚合的 `summary`，缺失时才回退到条目遍历。
    fn summary_counts(&self) -> SummaryCounts {
        // 后端 `summary` 的 upgraded/installed 只在非 dry-run 时统计真正写盘的条目
        // （dry-run 下 status=preview 被计入 skipped），故 dry-run 无法从 summary 还原
        // 「预览将升级 / 新装」的拆分，只能回退遍历，确保摘要行与现状逐字一致。
        if !self.dry_run {
            if let Some(counts) = SummaryCounts::from_backend(&self.summary) {
                return counts;
            }
        }
        self.counts_from_items()
    }

    fn counts_from_items(&self) -> SummaryCounts {
        let mut counts = SummaryCounts::default();
        for item in &self.items {
            let entry = UpgradeItem::new(item);
            match entry.status() {
                "upgraded" => counts.upgraded += 1,
                "installed" => counts.installed += 1,
                // dry-run 下会写盘的条目统一是 `preview`：有旧版本算升级，否则算首次安装，
                // 让摘要与真实结果同形。
                "preview" => {
                    if entry.has_previous_version() {
                        counts.upgraded += 1;
                    } else {
                        counts.installed += 1;
                    }
                }
                _ => {
                    if entry.is_unchanged() {
                        counts.unchanged += 1;
                    }
                }
            }
        }
        counts
    }
}

/// 摘要行所需的三项计数。
#[derive(Debug, Default, Clone, Copy)]
struct SummaryCounts {
    upgraded: usize,
    installed: usize,
    unchanged: usize,
}

impl SummaryCounts {
    /// 解析后端 `summary`：三项计数都在且为非负整数时返回 `Some`。
    fn from_backend(summary: &Value) -> Option<Self> {
        let count = |key: &str| {
            summary
                .get(key)
                .and_then(Value::as_u64)
                .map(|value| value as usize)
        };
        Some(Self {
            upgraded: count("upgraded")?,
            installed: count("installed")?,
            unchanged: count("unchanged")?,
        })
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
            .filter(|item| !UpgradeItem::new(item).is_unchanged())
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
            let entry = UpgradeItem::new(item);
            table.add_row(vec![
                Cell::new(entry.adapter_id()),
                kit::status_cell(entry.status_text(), entry.status_tone()),
                Cell::new(entry.version_display()),
                Cell::new(entry.hash_display()),
                Cell::new(entry.note_display()),
            ]);
        }
        writeln!(w, "{table}")?;

        let unchanged: Vec<String> = self
            .items
            .iter()
            .filter(|item| UpgradeItem::new(item).is_unchanged())
            .map(|item| UpgradeItem::new(item).adapter_id())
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

/// 单条升级结果的只读视图：集中封装「取字段 → 缺失/空串兜底」的重复逻辑。
struct UpgradeItem<'a>(&'a Value);

impl<'a> UpgradeItem<'a> {
    fn new(value: &'a Value) -> Self {
        Self(value)
    }

    /// 取非空字符串字段：缺失或空串统一视作 `None`。
    fn str_field(&self, key: &str) -> Option<&'a str> {
        self.0
            .get(key)
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
    }

    fn status(&self) -> &'a str {
        self.0.get("status").and_then(Value::as_str).unwrap_or("")
    }

    fn is_unchanged(&self) -> bool {
        self.status() == "unchanged"
    }

    fn has_previous_version(&self) -> bool {
        self.0
            .get("previous_version")
            .and_then(Value::as_str)
            .is_some()
    }

    fn adapter_id(&self) -> String {
        self.str_field("adapter_id").unwrap_or("—").to_string()
    }

    fn status_text(&self) -> String {
        let raw = self.status();
        if raw.is_empty() {
            "—".to_string()
        } else {
            raw.replace('_', " ")
        }
    }

    fn status_tone(&self) -> Tone {
        match self.status() {
            "upgraded" | "installed" => Tone::Ok,
            "preview" => Tone::Warn,
            "unchanged" => Tone::Neutral,
            "version_not_incremented" | "version_downgrade" => Tone::Error,
            _ => Tone::Neutral,
        }
    }

    fn version_display(&self) -> String {
        let version = self.str_field("version").unwrap_or("—");
        match self
            .str_field("previous_version")
            .filter(|previous| *previous != version)
        {
            Some(previous) => format!("{previous} -> {version}"),
            None => version.to_string(),
        }
    }

    fn hash_display(&self) -> String {
        self.0
            .get("activated_hash")
            .and_then(Value::as_str)
            .or_else(|| self.0.get("content_hash").and_then(Value::as_str))
            .filter(|hash| !hash.is_empty())
            .map(kit::short_hash)
            .unwrap_or_else(|| "—".to_string())
    }

    fn note_display(&self) -> String {
        if let Some(warning) = self.str_field("cleanup_warning") {
            return format!("cleanup warning: {warning}");
        }
        if let Some(reason) = self
            .str_field("reason")
            .filter(|reason| *reason != "unchanged")
        {
            return reason.replace('_', " ");
        }
        if let Some(diff) = self.0.get("file_diff").filter(|diff| !diff.is_null()) {
            let count = |key: &str| diff.get(key).and_then(Value::as_u64).unwrap_or(0);
            let added = count("added_count");
            let modified = count("modified_count");
            let removed = count("removed_count");
            let total = added + modified + removed;
            if total > 0 {
                return format!("{total} file(s) changed (+{added} ~{modified} -{removed})");
            }
        }
        String::new()
    }
}

#[cfg(test)]
#[path = "adapter_upgrade_tests.rs"]
mod tests;
