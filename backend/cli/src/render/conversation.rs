use super::{render_json_value, render_ok_json};
use crate::args::OutputFormat;
use crate::view_models::ConversationSessionViewModel;
use comfy_table::{presets::UTF8_FULL, Cell, Color, ContentArrangement, Table};

pub fn render_conversation_search(
    res: &asset_core::application::ConversationSearchResult,
    format: OutputFormat,
) {
    match format {
        OutputFormat::Json => {
            render_ok_json(res);
        }
        OutputFormat::Table => {
            println!(
                "Search query: \"{}\" | Matches: {} (Backend: {})",
                res.query, res.total_count, res.backend
            );
            if res.hits.is_empty() {
                println!("No conversation hits found.");
                return;
            }
            let mut table = Table::new();
            table.load_preset(UTF8_FULL);
            table.set_content_arrangement(ContentArrangement::Dynamic);
            table.set_header(vec![
                Cell::new("Session Title").fg(Color::Cyan),
                Cell::new("Adapter").fg(Color::Cyan),
                Cell::new("Type").fg(Color::Cyan),
                Cell::new("Parent").fg(Color::Cyan),
                Cell::new("Snippet").fg(Color::Cyan),
            ]);
            for hit in &res.hits {
                let clean_snippet = hit.snippet.trim().replace('\n', " ");
                let truncated = if clean_snippet.chars().count() > 80 {
                    format!("{}...", clean_snippet.chars().take(80).collect::<String>())
                } else {
                    clean_snippet
                };
                table.add_row(vec![
                    Cell::new(&hit.session.session.title),
                    Cell::new(&hit.session.session.adapter_id),
                    Cell::new(format!("{:?}", hit.card_type)),
                    Cell::new(parent_breadcrumb(hit)),
                    Cell::new(truncated),
                ]);
            }
            println!("{table}");
            println!("\nShowing {} hits", res.hits.len());
        }
    }
}

/// 子代理会话内命中的返回面包屑：`<父会话短 ID>#T<轮次>`。
fn parent_breadcrumb(hit: &asset_core::domain::conversations::ConversationSearchHit) -> String {
    let Some(parent_id) = hit.parent_session_id.as_deref() else {
        return "—".to_string();
    };
    let short = asset_core::domain::conversation_id_fragment(parent_id);
    match hit.parent_turn_index {
        Some(index) => format!("{short}#T{index}"),
        None => short,
    }
}

fn format_prompt_snippet(p: &str, max_len: usize) -> String {
    let single_line = p.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = single_line.chars().collect();
    if chars.len() > max_len {
        format!(
            "\"{}...\"",
            chars[..max_len.saturating_sub(3)]
                .iter()
                .collect::<String>()
        )
    } else {
        format!("\"{single_line}\"")
    }
}

pub fn render_conversation_sessions(
    sessions: &[asset_core::domain::conversations::ConversationSessionListItem],
    format: OutputFormat,
    window_expr: Option<&str>,
    watermarks: &std::collections::HashMap<String, u32>,
) {
    let now = chrono::Utc::now();
    let view_models: Vec<ConversationSessionViewModel> = sessions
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

    match format {
        OutputFormat::Json => {
            render_ok_json(&view_models);
        }
        OutputFormat::Table => {
            if view_models.is_empty() {
                println!("No conversation sessions found.");
                return;
            }
            let mut table = Table::new();
            table.load_preset(UTF8_FULL);
            table.set_content_arrangement(ContentArrangement::Dynamic);

            let prompt_header = if window_expr.is_some() {
                "PROMPT (ENTRY -> LATEST IN WINDOW)"
            } else {
                "LATEST PROMPT"
            };
            let turns_header = if window_expr.is_some() {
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

            for vm in &view_models {
                let prompt_display = if window_expr.is_some() {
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
                };

                let turns_display = if window_expr.is_some() {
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
                };

                table.add_row(vec![
                    Cell::new(&vm.short_id),
                    Cell::new(&vm.updated_at_human),
                    Cell::new(prompt_display),
                    Cell::new(turns_display),
                    Cell::new(&vm.project_name),
                    Cell::new(&vm.adapter_id),
                ]);
            }
            println!("{table}");
            if let Some(desc) = window_expr {
                println!("\nShowing {} active sessions {}", view_models.len(), desc);
            } else {
                println!(
                    "\nShowing latest {} sessions (sorted by recent activity)",
                    view_models.len()
                );
                println!("Hint: use --time 24h to see delta activity, or aiwc conversation outline <SHORT_ID> to inspect");
            }
        }
    }
}

/// 会话同步的人机二态渲染（#352）。
///
/// JSON 模式原样透出 #349 的结构化诊断（`outcome` / `skippedPlugins` /
/// `results` / `errors`），脚本可据此判定「空跑」而不是只看退出码；人类模式
/// 只回答两件事：本次到底发生了什么，以及下一步该敲哪条命令。
pub fn render_conversation_sync(result: &serde_json::Value, format: OutputFormat) {
    match format {
        OutputFormat::Json => {
            render_json_value(result);
        }
        OutputFormat::Table => render_conversation_sync_human(result),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, Default)]
#[serde(rename_all = "snake_case")]
enum SyncOutcomeKind {
    #[default]
    Ran,
    NoInstalledPlugins,
    NoEnabledPlugins,
    EnabledPluginsUnavailable,
    #[serde(other)]
    Other,
}

impl SyncOutcomeKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Ran => "ran",
            Self::NoInstalledPlugins => "no_installed_plugins",
            Self::NoEnabledPlugins => "no_enabled_plugins",
            Self::EnabledPluginsUnavailable => "enabled_plugins_unavailable",
            Self::Other => "unknown",
        }
    }

    fn empty_run_reason(self) -> &'static str {
        match self {
            Self::NoInstalledPlugins => "no conversation plugin is installed",
            Self::NoEnabledPlugins => "no conversation plugin is enabled",
            Self::EnabledPluginsUnavailable => {
                "every enabled conversation plugin is unavailable (missing or corrupt)"
            }
            Self::Ran | Self::Other => "no conversation plugin could take part",
        }
    }

    fn empty_run_hint(self) -> &'static str {
        match self {
            Self::NoInstalledPlugins => {
                "Hint: run 'aiwc conversation adapter upgrade <PACKAGE_DIR> --yes' to install a plugin, then 'aiwc conversation sync'"
            }
            Self::NoEnabledPlugins => {
                "Hint: run 'aiwc conversation adapter enable <PLUGIN_ID>', then 'aiwc conversation sync'"
            }
            Self::EnabledPluginsUnavailable => {
                "Hint: run 'aiwc conversation adapter upgrade <PACKAGE_DIR> --yes' to repair the plugin directory, then 'aiwc conversation sync'"
            }
            Self::Ran | Self::Other => {
                "Hint: run 'aiwc conversation adapter list' and 'aiwc conversation sync'"
            }
        }
    }
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct SkippedPluginView {
    #[serde(default = "default_sync_field")]
    plugin_id: String,
    #[serde(default = "default_sync_field")]
    reason: String,
}

fn default_sync_field() -> String {
    "-".to_string()
}

fn default_sync_mode() -> String {
    "incremental".to_string()
}

#[derive(Debug, Clone, serde::Deserialize, Default)]
struct ConversationSyncRenderView {
    #[serde(default)]
    outcome: SyncOutcomeKind,
    #[serde(default, rename = "skippedPlugins")]
    skipped_plugins: Vec<SkippedPluginView>,
    #[serde(default)]
    dry_run: bool,
    #[serde(default = "default_sync_mode")]
    mode: String,
    #[serde(default)]
    results: Vec<serde_json::Value>,
    #[serde(default)]
    errors: Vec<serde_json::Value>,
}

fn render_conversation_sync_human(result: &serde_json::Value) {
    let view: ConversationSyncRenderView =
        serde_json::from_value(result.clone()).unwrap_or_default();

    if view.outcome != SyncOutcomeKind::Ran {
        println!("Nothing was synced: {}.", view.outcome.empty_run_reason());
        // 空跑不是失败（退出码仍是 0），但必须有肉眼可见的原因与判定字段。
        println!("Reason: {}", view.outcome.as_str());
        println!("Progress: 0 sources · sync cursors unchanged");
        print_plugin_skips(&view.skipped_plugins);
        println!("{}", view.outcome.empty_run_hint());
        return;
    }

    let dry_run_marker = if view.dry_run { "DRY RUN — " } else { "" };
    println!(
        "{dry_run_marker}Synced {} source(s) in {} mode ({} error(s), {} plugin(s) skipped).",
        view.results.len(),
        view.mode,
        view.errors.len(),
        view.skipped_plugins.len()
    );
    print_plugin_skips(&view.skipped_plugins);
    if !view.skipped_plugins.is_empty() {
        println!(
            "Hint: run 'aiwc conversation adapter list' to inspect them, or enable a plugin with 'aiwc conversation adapter enable <PLUGIN_ID>' and run 'aiwc conversation sync' again"
        );
    }
}

fn print_plugin_skips(skipped_plugins: &[SkippedPluginView]) {
    if skipped_plugins.is_empty() {
        return;
    }
    println!("Skipped plugins:");
    for plugin in skipped_plugins {
        println!("  - {} ({})", plugin.plugin_id, plugin.reason);
    }
}

pub fn render_conversation_adapters(
    adapters: &[asset_core::domain::conversations::ConversationAdapter],
    format: OutputFormat,
) {
    match format {
        OutputFormat::Json => {
            render_ok_json(adapters);
        }
        OutputFormat::Table => {
            if adapters.is_empty() {
                println!("No conversation adapters installed.");
                return;
            }
            let mut table = Table::new();
            table.load_preset(UTF8_FULL);
            table.set_content_arrangement(ContentArrangement::Dynamic);
            table.set_header(vec![
                Cell::new("Adapter ID").fg(Color::Cyan),
                Cell::new("Name").fg(Color::Cyan),
                Cell::new("Version").fg(Color::Cyan),
                Cell::new("Kind").fg(Color::Cyan),
                Cell::new("Enabled").fg(Color::Cyan),
            ]);
            for a in adapters {
                table.add_row(vec![
                    Cell::new(&a.id),
                    Cell::new(&a.name),
                    Cell::new(&a.version),
                    Cell::new(format!("{:?}", a.kind)),
                    // Enablement is read from SQLite `plugin_enablements`, so the
                    // list must show it — this is where a disabled adapter is
                    // visible without a separate status call.
                    Cell::new(if a.enabled { "yes" } else { "no" }),
                ]);
            }
            println!("{table}");
            println!("\nTotal: {} adapters", adapters.len());
        }
    }
}

/// 审计输出的人类可读视图。
///
/// JSON 形态保持原样的机器可读契约；表格形态把派生索引的磁盘实占单独列出来，
/// 让"索引膨胀/孤儿代堆积"不必读原始 JSON 就能发现。
pub fn render_conversation_data_audit(value: &serde_json::Value, format: OutputFormat) {
    match format {
        OutputFormat::Json => {
            render_ok_json(value);
        }
        OutputFormat::Table => {
            if let Some(storage) = value.get("search_index_storage") {
                let field = |name: &str| {
                    storage
                        .get(name)
                        .map(|field| match field {
                            serde_json::Value::String(text) => text.clone(),
                            other => other.to_string(),
                        })
                        .unwrap_or_else(|| "-".to_string())
                };
                let mut table = Table::new();
                table.load_preset(UTF8_FULL);
                table.set_content_arrangement(ContentArrangement::Dynamic);
                table.set_header(vec![
                    Cell::new("Index Storage").fg(Color::Cyan),
                    Cell::new("Value").fg(Color::Cyan),
                ]);
                table.add_row(vec![Cell::new("Health"), Cell::new(field("health"))]);
                table.add_row(vec![
                    Cell::new("Active generation"),
                    Cell::new(field("active_generation")),
                ]);
                table.add_row(vec![
                    Cell::new("Documents"),
                    Cell::new(field("document_count")),
                ]);
                table.add_row(vec![
                    Cell::new("Active size (bytes)"),
                    Cell::new(field("active_size_bytes")),
                ]);
                table.add_row(vec![
                    Cell::new("Total on disk (bytes)"),
                    Cell::new(field("total_disk_bytes")),
                ]);
                let orphans = storage
                    .get("orphan_generation_count")
                    .and_then(serde_json::Value::as_i64)
                    .unwrap_or(0);
                let orphan_cell = if orphans > 0 {
                    Cell::new(format!("{orphans} (reclaimable)")).fg(Color::Yellow)
                } else {
                    Cell::new("0")
                };
                table.add_row(vec![Cell::new("Orphan generations"), orphan_cell]);
                println!("{table}");
            }
            println!(
                "{}",
                serde_json::to_string_pretty(value).unwrap_or_default()
            );
        }
    }
}

/// 只读清理候选：JSON 走标准信封，表格按分类分组并显式标出 `PROTECTED`。
pub fn render_conversation_cleanup_candidates(
    report: &asset_core::application::ConversationCleanupCandidateReport,
    format: OutputFormat,
) {
    use asset_core::application::ConversationCleanupCandidateCategory;

    match format {
        OutputFormat::Json => {
            render_ok_json(report);
        }
        OutputFormat::Table => {
            println!(
                "Cleanup candidates: {} total (missing_migrated {}, missing_stale {}, low_value_noise {})",
                report.total_count,
                report.summary.category_counts.missing_migrated,
                report.summary.category_counts.missing_stale,
                report.summary.category_counts.low_value_noise,
            );
            println!(
                "Reclaimable: {} | Protected (memory anchored): {} | Grace: {} days",
                human_bytes(report.summary.reclaimable_bytes),
                report.summary.protected_count,
                report.stale_grace_days,
            );
            println!(
                "Low-value guard: turns <= {} | first prompt < {} chars | size < {}",
                report.low_value_max_turns,
                report.low_value_max_chars,
                human_bytes(report.low_value_max_bytes),
            );

            if report.items.is_empty() {
                println!("No cleanup candidates matched the current filters.");
                return;
            }

            for category in ConversationCleanupCandidateCategory::ALL {
                let items: Vec<_> = report
                    .items
                    .iter()
                    .filter(|item| item.category == category)
                    .collect();
                if items.is_empty() {
                    continue;
                }
                println!("\n[{}] {} candidate(s)", category.as_str(), items.len());

                let mut table = Table::new();
                table.load_preset(UTF8_FULL);
                table.set_content_arrangement(ContentArrangement::Dynamic);
                table.set_header(vec![
                    Cell::new("Short ID").fg(Color::Cyan),
                    Cell::new("Source").fg(Color::Cyan),
                    Cell::new("Turns").fg(Color::Cyan),
                    Cell::new("Size").fg(Color::Cyan),
                    Cell::new("First prompt").fg(Color::Cyan),
                    Cell::new("Flags").fg(Color::Cyan),
                ]);
                for item in items {
                    let prompt = item
                        .first_prompt
                        .as_deref()
                        .unwrap_or("-")
                        .replace('\n', " ");
                    let mut flags = Vec::new();
                    if item.protected {
                        flags.push("PROTECTED");
                    }
                    if item.missing {
                        flags.push("MISSING");
                    }
                    let mut flag_cell = Cell::new(if flags.is_empty() {
                        "-".to_string()
                    } else {
                        flags.join(" ")
                    });
                    if item.protected {
                        flag_cell = flag_cell.fg(Color::Yellow);
                    }
                    table.add_row(vec![
                        Cell::new(&item.short_id),
                        Cell::new(&item.source_id),
                        Cell::new(item.turn_count),
                        Cell::new(human_bytes(item.estimated_bytes)),
                        Cell::new(prompt),
                        flag_cell,
                    ]);
                }
                println!("{table}");
            }

            if report.returned_count < report.total_count {
                println!(
                    "\nShowing {}/{} candidates (offset {}).",
                    report.returned_count, report.total_count, report.offset
                );
            }
        }
    }
}

/// 受控清理：JSON 走标准信封，表格分「将删除 / 已删除 / 受保护跳过 / 未找到」四段。
pub fn render_conversation_cleanup(
    report: &asset_core::application::ConversationCleanupReport,
    format: OutputFormat,
) {
    match format {
        OutputFormat::Json => {
            render_ok_json(report);
        }
        OutputFormat::Table => {
            let headline = match report.requested.mode {
                asset_core::application::ConversationCleanupMode::Sessions => "explicit sessions",
                asset_core::application::ConversationCleanupMode::Categories => "category filter",
            };
            if report.dry_run {
                println!("DRY RUN ({headline}): nothing is written without --yes.");
            } else {
                println!("CLEANUP ({headline}): deleted rows are gone and tombstoned.");
            }
            println!(
                "Resolved targets: {} | Protected skipped: {} | Not found: {}",
                report.resolved_count,
                report.skipped_protected.len(),
                report.not_found.len(),
            );

            if !report.targets.is_empty() {
                let title = if report.dry_run {
                    "Will delete"
                } else {
                    "Deleted"
                };
                println!("\n{}:", title);
                let mut table = Table::new();
                table.load_preset(UTF8_FULL);
                table.set_content_arrangement(ContentArrangement::Dynamic);
                table.set_header(vec![
                    Cell::new("Short ID").fg(Color::Cyan),
                    Cell::new("Source").fg(Color::Cyan),
                    Cell::new("External ID").fg(Color::Cyan),
                    Cell::new("Category").fg(Color::Cyan),
                    Cell::new("Flags").fg(Color::Cyan),
                ]);
                for target in &report.targets {
                    let flags = if target.memory_referenced {
                        "FORCED (memory)"
                    } else {
                        "-"
                    };
                    table.add_row(vec![
                        Cell::new(&target.short_id),
                        Cell::new(&target.source_id),
                        Cell::new(&target.external_id),
                        Cell::new(target.category.as_deref().unwrap_or("-")),
                        Cell::new(flags),
                    ]);
                }
                println!("{table}");
            }

            if !report.dry_run {
                println!(
                    "Cascade: sessions {} (subagent {}), turns {}, parts {} | tombstones {}",
                    report.deleted.sessions,
                    report.deleted.subagent_sessions,
                    report.deleted.turns,
                    report.deleted.parts,
                    report.tombstoned_count,
                );
            }

            if !report.skipped_protected.is_empty() {
                println!("\nProtected skipped (PROTECTED by memory anchor):");
                let mut table = Table::new();
                table.load_preset(UTF8_FULL);
                table.set_content_arrangement(ContentArrangement::Dynamic);
                table.set_header(vec![
                    Cell::new("Short ID").fg(Color::Cyan),
                    Cell::new("External ID").fg(Color::Cyan),
                    Cell::new("Category").fg(Color::Cyan),
                    Cell::new("Flags").fg(Color::Cyan),
                ]);
                for skipped in &report.skipped_protected {
                    table.add_row(vec![
                        Cell::new(&skipped.short_id),
                        Cell::new(&skipped.external_id),
                        Cell::new(skipped.category.as_deref().unwrap_or("-")),
                        Cell::new("PROTECTED"),
                    ]);
                }
                println!("{table}");
                println!("Use --force-referenced only if these memory anchors can be discarded.");
            }

            if !report.not_found.is_empty() {
                println!("\nNot found (ignored, command still succeeded):");
                for identifier in &report.not_found {
                    println!("  - {identifier}");
                }
            }

            let revision = report
                .search_revision
                .map(|value| value.to_string())
                .unwrap_or_else(|| "-".to_string());
            println!(
                "\nSearch revision: {} | Index status: {}",
                revision, report.index_status
            );
            if let Some(post_check) = report.post_check {
                println!(
                    "Post-check orphans: turns {} | parts {}",
                    post_check.orphan_turns, post_check.orphan_parts
                );
            }
        }
    }
}

fn human_bytes(bytes: i64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let bytes = bytes.max(0);
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}
