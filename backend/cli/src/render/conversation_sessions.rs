//! `aiwc conversation list` 的原生双模式视图（#422）。
//!
//! 迁移自 `render/conversation.rs::render_conversation_sessions`（旧 legacy 信封路径），
//! 目的只有一个：让 JSON 成功信封能带上同级 `meta`，而人类视图多一行 `Last sync:`。
//!
//! 不变量：
//! - `to_json_data()` 与迁移前逐字节一致（会话数组）；
//! - `meta` 严格三键语义：`{ "last_sync_at": <rfc3339|null>, "sync": { "status": ..., "warning": <string|null> } }`；
//! - 表头、列、表尾提示文案与迁移前完全一致，只在其后追加 `Last sync:` 一行。

use std::collections::HashMap;
use std::io::{self, Write};

use comfy_table::{presets::UTF8_FULL, Cell, Color, ContentArrangement, Table};

use crate::render::core::{OutputContext, Renderable};
use crate::service::conversation_presync::PresyncOutcome;
use crate::view_models::{format_relative_time, ConversationSessionViewModel};

/// 表尾 `Last sync:` 的三态（Table 的唯一渲染契约，JSON 只做投影）。
///
/// `last_sync_at` 描述的是「当前作用域内最近一次**成功** session 同步的记录时间」，
/// 与本次运行是否执行同步无关：`--no-sync` 也照常展示历史记录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LastSyncView {
    /// 当前作用域内存在成功的 session 同步记录（RFC3339 文本）。
    At(String),
    /// 当前作用域内无成功 session 同步记录（与本次是否执行同步无关）。
    ///
    /// 注意：这只表示「当前作用域内没有成功同步记录」，**不等于**「从未同步过」——
    /// 适配器被 unregister 后历史记录也会从作用域里消失。
    Never,
    /// `--adapter` 指向 web 适配器：session 同步时间对它没有意义，展示 `—`。
    ///
    /// **spec 未定义的第三态（有意解释）**：spec 只定义了「有成功记录 → 相对时间」
    /// 与「无成功记录 → `never`」两态。web 作用域落在两者之外——web 记录走网页采集
    /// 流水线，本地 session 同步从来不会跑，展示 `never` 会让用户以为「该去跑一次同步」。
    /// 所以这里单列一态展示 `—`，并且 JSON 侧与 `never` 一样投影为 `null`
    /// （三键形状锁死，不新增 `scope` 键）。不要把它回退成 `never`。
    WebScope,
}

/// 会话列表视图：会话行 + 表尾提示 + 前置同步结论。
pub struct ConversationSessionsViewModel {
    sessions: Vec<ConversationSessionViewModel>,
    window_expr: Option<String>,
    last_sync: LastSyncView,
    /// 前置同步的完整结论（状态 + 告警）。整块传递而不是拆成两个平行参数——
    /// 二者永远成对出现，拆开就会留下「状态换了告警没换」的空档（#422 review B3）。
    presync: PresyncOutcome,
}

impl ConversationSessionsViewModel {
    pub fn new(
        sessions: &[asset_core::domain::conversations::ConversationSessionListItem],
        window_expr: Option<String>,
        watermarks: &HashMap<String, u32>,
        last_sync: LastSyncView,
        presync: PresyncOutcome,
    ) -> Self {
        let now = chrono::Utc::now();
        let sessions = sessions
            .iter()
            .map(|item| {
                let watermark = asset_core::backend::domain::memory::lookup_watermark_in_index(
                    watermarks,
                    &item.session.id,
                )
                .unwrap_or(0);
                ConversationSessionViewModel::from_item_with_watermark(item, now, watermark)
            })
            .collect();
        Self {
            sessions,
            window_expr,
            last_sync,
            presync,
        }
    }

    /// Table 侧的 `Last sync:` 值（三态折叠只在这里发生）。
    fn last_sync_value(&self, now: chrono::DateTime<chrono::Utc>) -> String {
        match &self.last_sync {
            LastSyncView::At(at) => format_relative_time(Some(at), now),
            LastSyncView::Never => "never".to_string(),
            LastSyncView::WebScope => "—".to_string(),
        }
    }

    fn prompt_cell(&self, vm: &ConversationSessionViewModel) -> String {
        if self.window_expr.is_some() {
            match (vm.window_start_turn_index, vm.window_end_turn_index) {
                (Some(start), Some(end)) if start != end => {
                    let start_p = vm
                        .window_start_prompt
                        .as_deref()
                        .map(|p| format_prompt_snippet(p, 50))
                        .unwrap_or_else(|| "—".to_string());
                    let end_p = vm
                        .window_end_prompt
                        .as_deref()
                        .map(|p| format_prompt_snippet(p, 50))
                        .unwrap_or_else(|| "—".to_string());
                    format!("[T{start}] {start_p}\n[T{end}] {end_p}")
                }
                (Some(start), _) => {
                    let p_txt = vm
                        .window_start_prompt
                        .as_deref()
                        .or(vm.window_end_prompt.as_deref())
                        .or(vm.latest_prompt.as_deref())
                        .map(|p| format_prompt_snippet(p, 55))
                        .unwrap_or_else(|| "—".to_string());
                    format!("[T{start}] {p_txt}")
                }
                _ => vm
                    .latest_prompt
                    .as_deref()
                    .map(|p| format_prompt_snippet(p, 45))
                    .unwrap_or_else(|| "—".to_string()),
            }
        } else {
            vm.latest_prompt
                .as_deref()
                .map(|p| format_prompt_snippet(p, 45))
                .unwrap_or_else(|| "—".to_string())
        }
    }

    fn turns_cell(&self, vm: &ConversationSessionViewModel) -> String {
        if self.window_expr.is_some() {
            match (vm.window_start_turn_index, vm.window_end_turn_index) {
                (Some(start), Some(end)) if start != end => {
                    let w_count = vm.window_turn_count.unwrap_or(0);
                    format!("T{start}..{end} (+{w_count})\n(total {})", vm.turn_count)
                }
                (Some(start), _) => {
                    format!("T{start} (1 turn)\n(total {})", vm.turn_count)
                }
                _ => {
                    let w_count = vm.window_turn_count.unwrap_or(0);
                    if w_count > 0 {
                        format!("+{w_count} / {} turns", vm.turn_count)
                    } else {
                        format!("0 / {} turns (inactive)", vm.turn_count)
                    }
                }
            }
        } else if vm.turn_count == 1 {
            "1 turn".to_string()
        } else {
            format!("{} turns", vm.turn_count)
        }
    }
}

impl Renderable for ConversationSessionsViewModel {
    fn render_human(&self, w: &mut dyn Write, _ctx: &OutputContext) -> io::Result<()> {
        let now = chrono::Utc::now();
        let last_sync_line = format!("Last sync: {}", self.last_sync_value(now));

        if self.sessions.is_empty() {
            writeln!(w, "No conversation sessions found.")?;
            writeln!(w, "{last_sync_line}")?;
            return Ok(());
        }

        let mut table = Table::new();
        table.load_preset(UTF8_FULL);
        table.set_content_arrangement(ContentArrangement::Dynamic);

        let prompt_header = if self.window_expr.is_some() {
            "PROMPT (ENTRY -> LATEST IN WINDOW)"
        } else {
            "LATEST PROMPT"
        };
        let turns_header = if self.window_expr.is_some() {
            "WINDOW SPAN"
        } else {
            "TURNS"
        };

        table.set_header(vec![
            Cell::new("SHORT ID").fg(Color::Cyan),
            Cell::new("UPDATED").fg(Color::Cyan),
            Cell::new(prompt_header).fg(Color::Cyan),
            Cell::new(turns_header).fg(Color::Cyan),
            Cell::new("PROJECT").fg(Color::Cyan),
            Cell::new("ADAPTER").fg(Color::Cyan),
        ]);

        for vm in &self.sessions {
            table.add_row(vec![
                Cell::new(&vm.short_id),
                Cell::new(&vm.updated_at_human),
                Cell::new(self.prompt_cell(vm)),
                Cell::new(self.turns_cell(vm)),
                Cell::new(&vm.project_name),
                Cell::new(&vm.adapter_id),
            ]);
        }

        writeln!(w, "{table}")?;
        if let Some(desc) = &self.window_expr {
            writeln!(
                w,
                "\nShowing {} active sessions {}",
                self.sessions.len(),
                desc
            )?;
        } else {
            writeln!(
                w,
                "\nShowing latest {} sessions (sorted by recent activity)",
                self.sessions.len()
            )?;
            writeln!(w, "Hint: use --time 24h to see delta activity, or aiwc conversation outline <SHORT_ID> to inspect")?;
        }
        writeln!(w, "{last_sync_line}")
    }

    fn to_json_data(&self) -> serde_json::Value {
        serde_json::to_value(&self.sessions).unwrap_or(serde_json::Value::Null)
    }

    fn to_json_meta(&self) -> Option<serde_json::Value> {
        // `last_sync_at` = 当前作用域内最近一次**成功** session 同步的记录时间，
        // 与本次是否执行同步无关（`--no-sync` 时同样给出历史值，只是 `sync.status` 为
        // `skipped`）。JSON 消费者无法区分 `never` 与 web 作用域：两者都投影为 `null`；
        // 这是 spec 锁死的三键形状，不要为了消除这点差异新增 `scope` 键。
        let last_sync_at = match &self.last_sync {
            LastSyncView::At(at) => serde_json::Value::String(at.clone()),
            LastSyncView::Never | LastSyncView::WebScope => serde_json::Value::Null,
        };
        Some(serde_json::json!({
            "last_sync_at": last_sync_at,
            "sync": {
                "status": self.presync.status.as_str(),
                "warning": self.presync.warning,
            }
        }))
    }
}

/// 单行化 + 截断的实现在 [`crate::text::single_line_truncated`]（与告警摘要共用一份）。
fn format_prompt_snippet(p: &str, max_len: usize) -> String {
    format!(
        "\"{}\"",
        crate::text::single_line_truncated(p, max_len, "...")
    )
}
