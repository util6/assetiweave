//! 存量未迁移命令的表格渲染隔离层（待后续分批迁入 `Renderable`）。
//!
//! 仅做字节不变的搬运，防止新命令继续效仿散装 `render_*` 写法。

use crate::args::OutputFormat;
use asset_service::skills::{CatalogAsset, Source};
use comfy_table::{presets::UTF8_FULL, Cell, Color, ContentArrangement, Table};

use super::legacy::render_ok_json;

pub fn render_builtin_skills(
    skills: &[asset_service::skills::BuiltinSkillMetadata],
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
                Cell::new("Git Sync").fg(Color::Cyan),
                Cell::new("Root Path").fg(Color::Cyan),
                Cell::new("Status").fg(Color::Cyan),
            ]);
            for s in sources {
                let git_sync = s
                    .git_sync_status
                    .map(|status| status.as_str())
                    .unwrap_or("—");
                table.add_row(vec![
                    Cell::new(&s.id),
                    Cell::new(&s.name),
                    Cell::new(format!("{:?}", s.kind)),
                    Cell::new(git_sync),
                    Cell::new(&s.root_path),
                    Cell::new(s.last_scan_status.as_deref().unwrap_or("Never scanned")),
                ]);
            }
            println!("{table}");
            println!("\nTotal: {} sources", sources.len());
        }
    }
}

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
