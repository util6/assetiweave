//! 首批迁入新契约的真实双模式样板视图：`version` 与 `overview`。
//!
//! 两者此前由 `render::render_version` / `render::render_overview` 以 if-match 散装渲染，
//! 现统一实现 [`Renderable`]，人类视图与 JSON 信封字段都与迁移前逐字段等价。

use super::core::{OutputContext, Renderable};
use super::kit::{self, Tone};
use crate::view_models::{OverviewViewModel, VersionViewModel};
use comfy_table::Cell;
use serde_json::Value;
use std::io::{self, Write};

impl Renderable for VersionViewModel {
    fn render_human(&self, w: &mut dyn Write, ctx: &OutputContext) -> io::Result<()> {
        let mut table = kit::table(ctx);
        kit::header(&mut table, &["Component", "Version / Status"]);
        table.add_row(vec![
            Cell::new("CLI Native Binary"),
            Cell::new(&self.cli_version),
        ]);
        table.add_row(vec![
            Cell::new("Backend Core"),
            Cell::new(&self.engine_version),
        ]);
        table.add_row(vec![
            Cell::new("Runtime Compatibility"),
            if self.compatible {
                kit::status_cell("OK (In-Process)", Tone::Ok)
            } else {
                kit::status_cell("Incompatible", Tone::Error)
            },
        ]);
        writeln!(w, "{table}")
    }

    fn to_json_data(&self) -> Value {
        view_json_data(self)
    }
}

impl Renderable for OverviewViewModel {
    fn render_human(&self, w: &mut dyn Write, ctx: &OutputContext) -> io::Result<()> {
        let mut table = kit::table(ctx);
        kit::header(&mut table, &["Metric", "Count / State"]);
        table.add_row(vec![
            Cell::new("Registered Sources"),
            Cell::new(self.source_count.to_string()),
        ]);
        table.add_row(vec![
            Cell::new("Indexed Assets"),
            Cell::new(self.asset_count.to_string()),
        ]);
        table.add_row(vec![
            Cell::new("Target Profiles"),
            Cell::new(self.profile_count.to_string()),
        ]);
        table.add_row(vec![
            Cell::new("Last Scan Status"),
            Cell::new(&self.last_scan_status),
        ]);
        writeln!(w, "{table}")
    }

    fn to_json_data(&self) -> Value {
        view_json_data(self)
    }
}

/// 视图模型共用的 JSON 载荷转换：整体 `serde` 序列化，失败时回落 `Null`。
fn view_json_data<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

#[cfg(test)]
#[path = "views_tests.rs"]
mod tests;
