//! `aiwc skill mounts` 双模式视图模型（#466）。
//!
//! 物理挂载巡检记录字段稳定，JSON `data` 与其它列表命令一致为记录数组；
//! 人类模式输出可读状态表与总览脚注，绝不打印裸 JSON。

use crate::render::core::{OutputContext, Renderable};
use crate::render::kit::{self, Tone};
use asset_core::domain::{Asset, AssetMountStatus, PhysicalMountStateDto};
use comfy_table::Cell;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{self, Write};

/// 单条 Skill 物理挂载状态记录（含 Skill / 来源 / 目标 Profile 名称与展示路径）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillMountStatusRow {
    pub asset_id: String,
    pub skill_name: String,
    pub source_id: String,
    pub source_name: String,
    pub profile_id: String,
    pub profile_name: String,
    /// `mounted` | `not_mounted` | `conflict` | `broken`
    pub state: String,
    pub target_dir: String,
    pub target_path: String,
    pub display_target_dir: String,
    pub display_target_path: String,
    #[serde(default)]
    pub linked_source: Option<String>,
    #[serde(default)]
    pub display_linked_source: Option<String>,
}

impl SkillMountStatusRow {
    /// 由 `AppService` 物理挂载状态扫描结果与解析后的实体信息构建行视图。
    pub fn from_status(
        status: &AssetMountStatus,
        asset: &Asset,
        source_name: String,
        profile_name: impl Into<String>,
    ) -> Self {
        Self::from_parts(
            status,
            asset.name.clone(),
            asset.source_id.clone(),
            source_name,
            profile_name,
        )
    }

    /// 由状态快照与已知的 Skill / 来源 / Profile 名称构建行视图。
    pub fn from_parts(
        status: &AssetMountStatus,
        skill_name: String,
        source_id: String,
        source_name: String,
        profile_name: impl Into<String>,
    ) -> Self {
        Self {
            asset_id: status.asset_id.clone(),
            skill_name,
            source_id,
            source_name,
            profile_id: status.profile_id.clone(),
            profile_name: profile_name.into(),
            state: physical_state_label(status.state).to_string(),
            target_dir: status.target_dir.clone(),
            target_path: status.target_path.clone(),
            display_target_dir: status.display_target_dir.clone(),
            display_target_path: status.display_target_path.clone(),
            linked_source: status.linked_source.clone(),
            display_linked_source: status.display_linked_source.clone(),
        }
    }

    /// 异常状态（`conflict` / `broken`）判定。
    pub fn is_issue(&self) -> bool {
        matches!(self.state.as_str(), "conflict" | "broken")
    }
}

/// `aiwc skill mounts` 视图模型。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillMountsViewModel {
    pub rows: Vec<SkillMountStatusRow>,
}

impl SkillMountsViewModel {
    pub fn issue_count(&self) -> usize {
        self.rows.iter().filter(|row| row.is_issue()).count()
    }
}

fn physical_state_label(state: PhysicalMountStateDto) -> &'static str {
    match state {
        PhysicalMountStateDto::Mounted => "mounted",
        PhysicalMountStateDto::NotMounted => "not_mounted",
        PhysicalMountStateDto::Conflict => "conflict",
        PhysicalMountStateDto::Broken => "broken",
    }
}

fn state_cell(state: &str) -> Cell {
    match state {
        "mounted" => kit::status_cell(state, Tone::Ok),
        "conflict" | "broken" => kit::status_cell(state, Tone::Error),
        _ => kit::status_cell(state, Tone::Neutral),
    }
}

impl Renderable for SkillMountsViewModel {
    fn render_human(&self, w: &mut dyn Write, ctx: &OutputContext) -> io::Result<()> {
        if self.rows.is_empty() {
            return writeln!(w, "No mount statuses found.");
        }
        let mut table = kit::table(ctx);
        kit::header(
            &mut table,
            &["Profile", "Skill", "State", "Target Path", "Linked Source"],
        );
        for row in &self.rows {
            table.add_row(vec![
                Cell::new(format!("{} ({})", row.profile_name, row.profile_id)),
                Cell::new(&row.skill_name),
                state_cell(&row.state),
                Cell::new(&row.display_target_path),
                Cell::new(row.display_linked_source.as_deref().unwrap_or("—")),
            ]);
        }
        writeln!(w, "{table}")?;
        writeln!(
            w,
            "\nTotal: {} mount statuses ({} issues)",
            self.rows.len(),
            self.issue_count()
        )
    }

    fn to_json_data(&self) -> Value {
        serde_json::to_value(&self.rows).unwrap_or(Value::Null)
    }
}

#[cfg(test)]
#[path = "skill_mounts_tests.rs"]
mod tests;
