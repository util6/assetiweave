//! `aiwc profile list` 双模式视图（#462 / #464）。
//!
//! 数据来自 `AppService::list_profiles()` 的持久化真实目标 Profile（含自定义
//! Profile），并附带展示目标路径与已启用受管 Skill 挂载数。

use crate::render::core::{OutputContext, Renderable};
use crate::render::kit::{self, Tone};
use asset_service::skills::DeploymentStrategy;
use comfy_table::Cell;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{self, Write};

/// 部署策略的稳定 snake_case 标签（与 serde 序列化名一致）。
pub fn deployment_strategy_label(strategy: DeploymentStrategy) -> &'static str {
    match strategy {
        DeploymentStrategy::ManifestReference => "manifest_reference",
        DeploymentStrategy::SymlinkToSource => "symlink_to_source",
        DeploymentStrategy::CopyToTarget => "copy_to_target",
        DeploymentStrategy::Render => "render",
        DeploymentStrategy::Append => "append",
        DeploymentStrategy::ConfigMerge => "config_merge",
    }
}

/// 单条持久化目标 Profile 记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileListRow {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub app_kind: Option<String>,
    #[serde(default)]
    pub scope: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_root: Option<String>,
    pub enabled: bool,
    pub deployment_strategy: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manifest_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projection_path: Option<String>,
    #[serde(default)]
    pub display_target_paths: Vec<String>,
    /// 该 Profile 上启用的受管 Skill 挂载数量。
    pub mounted_skill_count: usize,
}

/// `aiwc profile list` 视图模型。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileListViewModel {
    pub rows: Vec<ProfileListRow>,
}

impl Renderable for ProfileListViewModel {
    fn render_human(&self, w: &mut dyn Write, ctx: &OutputContext) -> io::Result<()> {
        if self.rows.is_empty() {
            return writeln!(w, "No target profiles found.");
        }
        let mut table = kit::table(ctx);
        kit::header(
            &mut table,
            &[
                "Profile ID",
                "Name",
                "App Kind",
                "Scope",
                "Enabled",
                "Deployment Strategy",
                "Display Target Paths",
                "Mounted Skills",
            ],
        );
        for row in &self.rows {
            let paths = if row.display_target_paths.is_empty() {
                "—".to_string()
            } else {
                row.display_target_paths.join(", ")
            };
            table.add_row(vec![
                Cell::new(&row.id),
                Cell::new(&row.name),
                Cell::new(row.app_kind.as_deref().unwrap_or("—")),
                Cell::new(if row.scope.is_empty() {
                    "global"
                } else {
                    row.scope.as_str()
                }),
                if row.enabled {
                    kit::status_cell("enabled", Tone::Ok)
                } else {
                    kit::status_cell("disabled", Tone::Warn)
                },
                Cell::new(&row.deployment_strategy),
                Cell::new(paths),
                Cell::new(row.mounted_skill_count.to_string()),
            ]);
        }
        writeln!(w, "{table}")?;
        writeln!(w, "\nTotal: {} target profiles", self.rows.len())
    }

    fn to_json_data(&self) -> Value {
        serde_json::to_value(&self.rows).unwrap_or(Value::Null)
    }
}

#[cfg(test)]
#[path = "profile_tests.rs"]
mod tests;
