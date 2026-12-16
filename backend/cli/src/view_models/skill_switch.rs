//! `aiwc skill group switch` 互斥挂载切换双模式视图模型（#466）。
//!
//! 预览与执行共用同一视图：JSON 载荷稳定包含 `keep / mount / unmount / skipped`
//! 与计数、分组摘要、执行后状态及错误；人类模式输出紧凑计划/结果表与摘要，
//! 绝不打印裸 JSON。

use super::skill_actions::{SkillActionErrorView, SkillGroupSummaryView};
use super::skill_mounts::SkillMountStatusRow;
use crate::error::CliError;
use crate::render::core::{OutputContext, Renderable};
use crate::render::kit::{self, Tone};
use comfy_table::Cell;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{self, Write};

/// 单条 `keep` / `mount` / `unmount` 计划项。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillGroupSwitchItemView {
    pub asset_id: String,
    pub name: String,
}

/// 单条 `skipped` 计划项（含明确跳过原因）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillGroupSwitchSkippedView {
    pub asset_id: String,
    pub name: String,
    pub reason: String,
}

/// `aiwc skill group switch` 双模式视图（只读预览或 `--yes` 收敛结果）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillGroupSwitchViewModel {
    /// 固定为 `group_switch`。
    pub action: String,
    /// 仅预览时为 `true`（未传 `--yes` 或传入 `--dry-run`）。
    pub dry_run: bool,
    /// 是否真实执行收敛。
    pub applied: bool,
    pub profile_id: String,
    pub profile_name: String,
    #[serde(default)]
    pub group_ids: Vec<String>,
    #[serde(default)]
    pub groups: Vec<SkillGroupSummaryView>,
    #[serde(default)]
    pub selected_skill_ids: Vec<String>,
    #[serde(default)]
    pub keep: Vec<SkillGroupSwitchItemView>,
    #[serde(default)]
    pub mount: Vec<SkillGroupSwitchItemView>,
    #[serde(default)]
    pub unmount: Vec<SkillGroupSwitchItemView>,
    #[serde(default)]
    pub skipped: Vec<SkillGroupSwitchSkippedView>,
    pub keep_count: usize,
    pub mount_count: usize,
    pub unmount_count: usize,
    pub skipped_count: usize,
    /// 执行后的物理挂载状态快照；只读预览时为空。
    #[serde(default)]
    pub statuses: Vec<SkillMountStatusRow>,
    #[serde(default)]
    pub errors: Vec<SkillActionErrorView>,
    pub error_count: usize,
}

impl SkillGroupSwitchViewModel {
    /// 执行阶段出现部分失败时返回明确错误态（携带完整结构化结果）。
    pub fn failure_error(&self) -> Option<CliError> {
        if self.error_count == 0 {
            return None;
        }
        Some(
            CliError::new(
                "PARTIAL_FAILURE",
                format!(
                    "skill group switch completed with {} error(s) on profile {}",
                    self.error_count, self.profile_id
                ),
            )
            .with_hint("review the reported errors and retry")
            .with_details(serde_json::to_value(self).unwrap_or(Value::Null)),
        )
    }
}

fn action_cell(label: &str, tone: Tone) -> Cell {
    kit::status_cell(label, tone)
}

impl Renderable for SkillGroupSwitchViewModel {
    fn render_human(&self, w: &mut dyn Write, ctx: &OutputContext) -> io::Result<()> {
        let title = if self.applied {
            "Group switch result"
        } else {
            "Group switch plan"
        };
        writeln!(w, "{title}")?;
        writeln!(w, "Profile: {} ({})", self.profile_name, self.profile_id)?;
        let group_labels = self
            .groups
            .iter()
            .map(|group| {
                format!(
                    "{} ({}, {} members)",
                    group.group_name, group.group_id, group.member_count
                )
            })
            .collect::<Vec<_>>();
        let groups_text = if group_labels.is_empty() {
            "—".to_string()
        } else {
            group_labels.join(", ")
        };
        writeln!(w, "Groups: {groups_text}")?;
        let total = self.keep.len() + self.mount.len() + self.unmount.len() + self.skipped.len();
        if total == 0 {
            writeln!(w, "No skill changes required.")?;
        } else {
            let mut table = kit::table(ctx);
            kit::header(&mut table, &["Action", "Skill", "Asset ID", "Reason"]);
            for item in &self.keep {
                table.add_row(vec![
                    action_cell("keep", Tone::Neutral),
                    Cell::new(&item.name),
                    Cell::new(&item.asset_id),
                    Cell::new("already mounted"),
                ]);
            }
            for item in &self.mount {
                table.add_row(vec![
                    action_cell("mount", Tone::Ok),
                    Cell::new(&item.name),
                    Cell::new(&item.asset_id),
                    Cell::new("not mounted"),
                ]);
            }
            for item in &self.unmount {
                table.add_row(vec![
                    action_cell("unmount", Tone::Warn),
                    Cell::new(&item.name),
                    Cell::new(&item.asset_id),
                    Cell::new("out of selected groups or managed mount"),
                ]);
            }
            for item in &self.skipped {
                table.add_row(vec![
                    action_cell("skipped", Tone::Error),
                    Cell::new(&item.name),
                    Cell::new(&item.asset_id),
                    Cell::new(&item.reason),
                ]);
            }
            writeln!(w, "{table}")?;
        }
        writeln!(
            w,
            "\nKeep: {}  Mount: {}  Unmount: {}  Skipped: {}",
            self.keep_count, self.mount_count, self.unmount_count, self.skipped_count
        )?;
        for error in &self.errors {
            writeln!(
                w,
                "Error [{}] {}: {}",
                error.asset_id,
                error.asset_name.as_deref().unwrap_or(&error.asset_id),
                error.message
            )?;
        }
        if !self.applied {
            writeln!(
                w,
                "{}",
                kit::hint_line("run the same command with --yes to apply this switch plan")
            )?;
        }
        Ok(())
    }

    fn to_json_data(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

#[cfg(test)]
#[path = "skill_switch_tests.rs"]
mod tests;
