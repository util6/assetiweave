//! 通用终端构建件：统一表格外观、状态徽章、短哈希、折叠列表、字节格式化与 Hint 脚注。
//!
//! 所有构建件都从 [`OutputContext`] 读取着色决策，禁止各命令自行判断 `NO_COLOR`。

use super::core::OutputContext;
use comfy_table::{presets::UTF8_FULL, Cell, Color, ContentArrangement, Table};

/// 状态徽章的语气（决定着色，不决定文案）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Ok,
    Warn,
    Error,
    Neutral,
}

/// 已按 `ctx.color` 配置好样式与宽度策略的空表格。
pub fn table(ctx: &OutputContext) -> Table {
    let mut table = Table::new();
    table.load_preset(UTF8_FULL);
    table.set_content_arrangement(ContentArrangement::Dynamic);
    if ctx.color {
        table.enforce_styling();
    } else {
        table.force_no_tty();
    }
    table
}

/// 批量写入着色表头。
pub fn header(table: &mut Table, labels: &[&str]) {
    table.set_header(
        labels
            .iter()
            .map(|label| Cell::new(label).fg(Color::Cyan))
            .collect::<Vec<_>>(),
    );
}

/// 状态徽章单元格。
pub fn status_cell(text: impl Into<String>, tone: Tone) -> Cell {
    let color = match tone {
        Tone::Ok => Color::Green,
        Tone::Warn => Color::Yellow,
        Tone::Error => Color::Red,
        Tone::Neutral => Color::DarkGrey,
    };
    Cell::new(text.into()).fg(color)
}

/// 截断到 12 位短哈希（按字符边界安全截断，不追加省略号）。
pub fn short_hash(hash: &str) -> String {
    hash.chars().take(12).collect()
}

/// 折叠列表：`Unchanged (2): alpha, beta`；空列表返回空串。
pub fn folded_list(label: &str, items: &[String]) -> String {
    if items.is_empty() {
        return String::new();
    }
    format!("{label} ({}): {}", items.len(), items.join(", "))
}

/// 人类可读字节数（1024 进制，保留一位小数）。
pub fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1024.0;
    let mut unit = UNITS[0];
    for candidate in UNITS.iter().skip(1) {
        if value < 1024.0 {
            break;
        }
        value /= 1024.0;
        unit = candidate;
    }
    format!("{value:.1} {unit}")
}

/// `Hint:` 脚注：可执行命令原样保留，自由文案则包装为 `run '...'` 形式。
pub fn hint_line(hint: &str) -> String {
    if hint.starts_with("run ") {
        format!("Hint: {hint}")
    } else {
        format!("Hint: run '{hint}'")
    }
}

#[cfg(test)]
#[path = "kit_tests.rs"]
mod tests;
