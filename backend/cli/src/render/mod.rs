//! 输出层：`core` 双模式契约 + `kit` 通用终端构建件 + `legacy` 过渡适配层。
//!
//! `views` 承载已迁入新契约的命令视图；本文件内其余散装 `render_*` 函数属于
//! 尚未迁移的存量命令，由现有 CLI 集成测试逐字节守护，分批清偿。

pub mod core;
pub mod kit;
pub mod legacy;
mod views;

pub use core::{CommandOutput, OutputRenderer};

use crate::args::OutputFormat;
use asset_core::domain::{CatalogAsset, Source, TargetProfileDescriptor, Tenant};
use comfy_table::{presets::UTF8_FULL, Cell, Color, ContentArrangement, Table};
use legacy::{LegacyJsonOutput, LegacyMode};
use serde::Serialize;
use serde_json::Value;

/// 把任意可序列化载荷经 [`LegacyJsonOutput`] 过渡层发射到真实 stdout。
///
/// 序列化失败时以 `null` 作为载荷（与成功路径字节一致；仅在理论失败时兜底）。
fn emit_legacy<T: Serialize + ?Sized>(val: &T, format: OutputFormat, mode: LegacyMode) {
    let value = serde_json::to_value(val).unwrap_or(Value::Null);
    let renderer = OutputRenderer::from_env(format);
    let _ = renderer.emit(CommandOutput::structured(LegacyJsonOutput::with_mode(
        value, mode,
    )));
}

pub fn render_ok_json<T: Serialize + ?Sized>(val: &T) {
    // 旧 `render_ok_json`：任何格式都打印带信封的 pretty JSON。
    emit_legacy(val, OutputFormat::Table, LegacyMode::AlwaysEnveloped);
}

pub fn render_json_value(val: &serde_json::Value) {
    render_ok_json(val);
}

pub fn render_generic<T: Serialize + ?Sized>(val: &T, format: OutputFormat) {
    // 旧 `render_generic`：json 打信封、table 打不带信封的 pretty JSON。
    emit_legacy(val, format, LegacyMode::FormatAware);
}

pub fn render_skills(skills: &[CatalogAsset], format: OutputFormat) {
    match format {
        OutputFormat::Json => {
            render_ok_json(skills);
        }
        OutputFormat::Table => {
            if skills.is_empty() {
                println!("No skills found in the catalog.");
                return;
            }
            let mut table = Table::new();
            table.load_preset(UTF8_FULL);
            table.set_content_arrangement(ContentArrangement::Dynamic);
            table.set_header(vec![
                Cell::new("Name").fg(Color::Cyan),
                Cell::new("ID").fg(Color::Cyan),
                Cell::new("Source").fg(Color::Cyan),
                Cell::new("Display Path").fg(Color::Cyan),
            ]);
            for item in skills {
                table.add_row(vec![
                    Cell::new(&item.asset.name),
                    Cell::new(&item.asset.id),
                    Cell::new(&item.asset.source_id),
                    Cell::new(&item.display_path),
                ]);
            }
            println!("{table}");
            println!("\nTotal: {} skills", skills.len());
        }
    }
}

pub fn render_builtin_skills(
    skills: &[asset_core::application::BuiltinSkillMetadata],
    format: OutputFormat,
) {
    match format {
        OutputFormat::Json => {
            render_ok_json(skills);
        }
        OutputFormat::Table => {
            if skills.is_empty() {
                println!("No built-in skills found.");
                return;
            }
            let mut table = Table::new();
            table.load_preset(UTF8_FULL);
            table.set_content_arrangement(ContentArrangement::Dynamic);
            table.set_header(vec![
                Cell::new("Name").fg(Color::Cyan),
                Cell::new("ID").fg(Color::Cyan),
                Cell::new("Description").fg(Color::Cyan),
            ]);
            for item in skills {
                table.add_row(vec![
                    Cell::new(&item.name),
                    Cell::new(&item.id),
                    Cell::new(&item.description),
                ]);
            }
            println!("{table}");
            println!("\nTotal: {} built-in skills", skills.len());
        }
    }
}

pub fn render_assets(assets: &[CatalogAsset], format: OutputFormat) {
    match format {
        OutputFormat::Json => {
            render_ok_json(assets);
        }
        OutputFormat::Table => {
            if assets.is_empty() {
                println!("No assets found.");
                return;
            }
            let mut table = Table::new();
            table.load_preset(UTF8_FULL);
            table.set_content_arrangement(ContentArrangement::Dynamic);
            table.set_header(vec![
                Cell::new("Name").fg(Color::Cyan),
                Cell::new("Kind").fg(Color::Cyan),
                Cell::new("Source ID").fg(Color::Cyan),
                Cell::new("Display Path").fg(Color::Cyan),
            ]);
            for item in assets {
                table.add_row(vec![
                    Cell::new(&item.asset.name),
                    Cell::new(format!("{:?}", item.asset.kind)),
                    Cell::new(&item.asset.source_id),
                    Cell::new(&item.display_path),
                ]);
            }
            println!("{table}");
            println!("\nTotal: {} assets", assets.len());
        }
    }
}

pub fn render_sources(sources: &[Source], format: OutputFormat) {
    match format {
        OutputFormat::Json => {
            render_ok_json(sources);
        }
        OutputFormat::Table => {
            if sources.is_empty() {
                println!("No registered sources found.");
                return;
            }
            let mut table = Table::new();
            table.load_preset(UTF8_FULL);
            table.set_content_arrangement(ContentArrangement::Dynamic);
            table.set_header(vec![
                Cell::new("ID").fg(Color::Cyan),
                Cell::new("Name").fg(Color::Cyan),
                Cell::new("Kind").fg(Color::Cyan),
                Cell::new("Root Path").fg(Color::Cyan),
                Cell::new("Status").fg(Color::Cyan),
            ]);
            for s in sources {
                table.add_row(vec![
                    Cell::new(&s.id),
                    Cell::new(&s.name),
                    Cell::new(format!("{:?}", s.kind)),
                    Cell::new(&s.root_path),
                    Cell::new(s.last_scan_status.as_deref().unwrap_or("Never scanned")),
                ]);
            }
            println!("{table}");
            println!("\nTotal: {} sources", sources.len());
        }
    }
}

pub fn render_tenants(tenants: &[Tenant], active_id: Option<&str>, format: OutputFormat) {
    match format {
        OutputFormat::Json => {
            render_ok_json(tenants);
        }
        OutputFormat::Table => {
            let mut table = Table::new();
            table.load_preset(UTF8_FULL);
            table.set_content_arrangement(ContentArrangement::Dynamic);
            table.set_header(vec![
                Cell::new("Active").fg(Color::Cyan),
                Cell::new("ID").fg(Color::Cyan),
                Cell::new("Name").fg(Color::Cyan),
            ]);
            for t in tenants {
                let is_active = active_id.map(|id| id == t.id).unwrap_or(false);
                let mark = if is_active {
                    Cell::new("✓").fg(Color::Green)
                } else {
                    Cell::new(" ")
                };
                table.add_row(vec![mark, Cell::new(&t.id), Cell::new(&t.name)]);
            }
            println!("{table}");
        }
    }
}

pub fn render_profiles(profiles: &[TargetProfileDescriptor], format: OutputFormat) {
    match format {
        OutputFormat::Json => {
            render_ok_json(profiles);
        }
        OutputFormat::Table => {
            if profiles.is_empty() {
                println!("No target profiles found.");
                return;
            }
            let mut table = Table::new();
            table.load_preset(UTF8_FULL);
            table.set_content_arrangement(ContentArrangement::Dynamic);
            table.set_header(vec![
                Cell::new("Profile ID").fg(Color::Cyan),
                Cell::new("Name").fg(Color::Cyan),
                Cell::new("App Kind").fg(Color::Cyan),
                Cell::new("Deployment Strategy").fg(Color::Cyan),
            ]);
            for p in profiles {
                table.add_row(vec![
                    Cell::new(&p.id),
                    Cell::new(&p.name),
                    Cell::new(format!("{:?}", p.app_kind_compat)),
                    Cell::new(format!("{:?}", p.deployment_strategy)),
                ]);
            }
            println!("{table}");
            println!("\nTotal: {} target profiles", profiles.len());
        }
    }
}

pub mod account;
pub use account::*;
pub mod conversation;
pub use conversation::*;
pub mod conversation_sessions;
pub use conversation_sessions::*;
pub mod memory;
pub use memory::*;

pub fn render_doctor(report: &serde_json::Value, format: OutputFormat) {
    match format {
        OutputFormat::Json => {
            render_ok_json(report);
        }
        OutputFormat::Table => {
            let checks = report.get("checks").and_then(serde_json::Value::as_array);

            let Some(checks) = checks else {
                println!(
                    "{}",
                    serde_json::to_string_pretty(report).unwrap_or_default()
                );
                return;
            };

            let mut table = Table::new();
            table.load_preset(UTF8_FULL);
            table.set_content_arrangement(ContentArrangement::Dynamic);
            table.set_header(vec![
                Cell::new("Diagnostic Check").fg(Color::Cyan),
                Cell::new("Status").fg(Color::Cyan),
                Cell::new("Message / Output").fg(Color::Cyan),
            ]);

            for c in checks {
                let name = c
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("");
                let status = c
                    .get("status")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("");
                let message = c
                    .get("message")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("");

                let status_cell = match status {
                    "pass" => Cell::new(status).fg(Color::Green),
                    "fail" => Cell::new(status).fg(Color::Red),
                    _ => Cell::new(status).fg(Color::Yellow),
                };

                table.add_row(vec![Cell::new(name), status_cell, Cell::new(message)]);
            }
            println!("{table}");
        }
    }
}

pub fn render_harvester_templates(
    templates: &[crate::service::harvester::TemplateSummary],
    format: OutputFormat,
) {
    match format {
        OutputFormat::Json => {
            render_ok_json(&serde_json::json!({ "templates": templates }));
        }
        OutputFormat::Table => {
            if templates.is_empty() {
                println!("No harvester templates found.");
                return;
            }
            let mut table = Table::new();
            table.load_preset(UTF8_FULL);
            table.set_content_arrangement(ContentArrangement::Dynamic);
            table.set_header(vec![
                Cell::new("Template ID").fg(Color::Cyan),
                Cell::new("Name").fg(Color::Cyan),
                Cell::new("Version").fg(Color::Cyan),
                Cell::new("Installed").fg(Color::Cyan),
                Cell::new("Description").fg(Color::Cyan),
            ]);

            for t in templates {
                table.add_row(vec![
                    Cell::new(&t.id),
                    Cell::new(&t.name),
                    Cell::new(&t.version),
                    if t.installed {
                        Cell::new("YES").fg(Color::Green)
                    } else {
                        Cell::new("NO").fg(Color::DarkGrey)
                    },
                    Cell::new(&t.description),
                ]);
            }
            println!("{table}");
        }
    }
}
