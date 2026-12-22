//! Dual-mode views for `aiwc skill` action commands (#462 / #465):
//! `skill mount / unmount / backup / delete` and
//! `skill group mount / unmount`.
//!
//! JSON payloads keep verifiable counts (`requested_count`, `updated_count`,
//! `error_count`) plus per-target results and errors; human mode renders a
//! compact plan/result table instead of raw JSON.

use super::failure::partial_failure_error;
use super::mount_state::state_cell;
use crate::render::core::{OutputContext, Renderable};
use crate::render::kit;
use asset_service::skills::AssetMount;
use comfy_table::Cell;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{self, Write};

/// 单条 Skill 挂载/卸载明细（执行结果或 dry-run 预览）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillMountItemView {
    pub asset_id: String,
    pub asset_name: String,
    #[serde(default)]
    pub source_id: String,
    #[serde(default)]
    pub source_name: String,
    pub target_path: String,
    pub display_target_path: String,
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mount_enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linked_source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_linked_source: Option<String>,
}

/// 单条失败明细。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillActionErrorView {
    pub asset_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_name: Option<String>,
    pub message: String,
}

/// 单个目标 Profile 的结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillMountTargetView {
    pub profile_id: String,
    pub profile_name: String,
    pub requested_count: usize,
    pub updated_count: usize,
    pub error_count: usize,
    #[serde(default)]
    pub items: Vec<SkillMountItemView>,
    #[serde(default)]
    pub errors: Vec<SkillActionErrorView>,
}

/// `aiwc skill mount / unmount` 双模式视图。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillMountViewModel {
    /// `mount` | `unmount` | `unmount_all`
    pub action: String,
    pub dry_run: bool,
    pub enabled: bool,
    pub requested_count: usize,
    pub updated_count: usize,
    pub error_count: usize,
    #[serde(default)]
    pub results: Vec<SkillMountTargetView>,
    #[serde(default)]
    pub errors: Vec<SkillActionErrorView>,
}

/// 分组摘要。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillGroupSummaryView {
    pub group_id: String,
    pub group_name: String,
    pub member_count: usize,
}

/// `aiwc skill group mount / unmount` 双模式视图。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillGroupMountViewModel {
    /// `group_mount` | `group_unmount`
    pub action: String,
    pub dry_run: bool,
    pub enabled: bool,
    #[serde(default)]
    pub group_ids: Vec<String>,
    #[serde(default)]
    pub groups: Vec<SkillGroupSummaryView>,
    pub requested_count: usize,
    pub updated_count: usize,
    pub error_count: usize,
    #[serde(default)]
    pub results: Vec<SkillMountTargetView>,
    #[serde(default)]
    pub errors: Vec<SkillActionErrorView>,
}

/// 单条批量备份结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillBackupItemView {
    pub requested_ref: String,
    pub asset_id: String,
    pub name: String,
    pub source_id: String,
    pub source_name: String,
    pub display_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_backup_path: Option<String>,
}

/// 单条 Skill 备份失败明细。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillBackupErrorView {
    pub requested_ref: String,
    pub asset_id: String,
    pub message: String,
}

/// 部分失败时的结构化备份结果明细（作为 `PARTIAL_FAILURE` 的 `details`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillBackupFailureView {
    pub requested_count: usize,
    pub backed_up_count: usize,
    pub error_count: usize,
    #[serde(default)]
    pub items: Vec<SkillBackupItemView>,
    #[serde(default)]
    pub errors: Vec<SkillBackupErrorView>,
}

/// `aiwc skill backup` 双模式视图。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillBackupViewModel {
    pub requested_count: usize,
    pub backed_up_count: usize,
    #[serde(default)]
    pub items: Vec<SkillBackupItemView>,
}

/// `aiwc skill delete` 双模式视图（预览或执行结果）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillDeleteViewModel {
    pub dry_run: bool,
    pub deleted: bool,
    pub asset_id: String,
    pub asset_name: String,
    pub source_id: String,
    pub source_name: String,
    pub display_path: String,
    pub unmount: bool,
    #[serde(default)]
    pub enabled_mounts: Vec<AssetMount>,
}

fn render_target_table(
    w: &mut dyn Write,
    ctx: &OutputContext,
    targets: &[SkillMountTargetView],
) -> io::Result<usize> {
    let mut table = kit::table(ctx);
    kit::header(
        &mut table,
        &["Profile", "Skill", "State", "Mount", "Target Path"],
    );
    let mut rows = 0;
    for target in targets {
        for item in &target.items {
            let mount_label = match item.mount_enabled {
                Some(true) => "enabled",
                Some(false) => "disabled",
                None => "preview",
            };
            table.add_row(vec![
                Cell::new(format!("{} ({})", target.profile_name, target.profile_id)),
                Cell::new(&item.asset_name),
                state_cell(&item.state),
                Cell::new(mount_label),
                Cell::new(&item.display_target_path),
            ]);
            rows += 1;
        }
    }
    if rows == 0 {
        writeln!(w, "No items to process.")?;
    } else {
        writeln!(w, "{table}")?;
    }
    for target in targets {
        for error in &target.errors {
            writeln!(
                w,
                "Error [{}] {}: {}",
                target.profile_id, error.asset_id, error.message
            )?;
        }
    }
    Ok(rows)
}

impl SkillMountViewModel {
    /// 部分失败时返回明确的非零错误态（携带完整结构化结果）。
    pub fn failure_error(&self) -> Option<crate::error::CliError> {
        let label = match self.action.as_str() {
            "unmount" | "unmount_all" => "skill unmount",
            _ => "skill mount",
        };
        partial_failure_error(
            self.error_count,
            format!(
                "{label} completed with {} error(s); {} of {} target operation(s) succeeded",
                self.error_count, self.updated_count, self.requested_count
            ),
            self,
        )
    }
}

impl Renderable for SkillMountViewModel {
    fn render_human(&self, w: &mut dyn Write, ctx: &OutputContext) -> io::Result<()> {
        let title = match (self.action.as_str(), self.dry_run) {
            ("mount", true) => "Mount plan (dry-run)",
            ("mount", false) => "Mount result",
            ("unmount_all", true) => "Unmount all plan (dry-run)",
            ("unmount_all", false) => "Unmount all result",
            ("unmount", true) => "Unmount plan (dry-run)",
            ("unmount", false) => "Unmount result",
            _ => "Skill action",
        };
        writeln!(w, "{title}")?;
        render_target_table(w, ctx, &self.results)?;
        writeln!(
            w,
            "\nRequested: {}  Updated: {}  Errors: {}",
            self.requested_count, self.updated_count, self.error_count
        )?;
        if self.dry_run {
            let hint = if self.action == "unmount_all" {
                "run without --dry-run and pass --yes to apply"
            } else {
                "run without --dry-run to apply"
            };
            writeln!(w, "{}", kit::hint_line(hint))?;
        }
        Ok(())
    }

    fn to_json_data(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

impl SkillGroupMountViewModel {
    pub fn failure_error(&self) -> Option<crate::error::CliError> {
        let label = match self.action.as_str() {
            "group_unmount" => "skill group unmount",
            _ => "skill group mount",
        };
        partial_failure_error(
            self.error_count,
            format!(
                "{label} completed with {} error(s); {} of {} target operation(s) succeeded",
                self.error_count, self.updated_count, self.requested_count
            ),
            self,
        )
    }
}

impl Renderable for SkillGroupMountViewModel {
    fn render_human(&self, w: &mut dyn Write, ctx: &OutputContext) -> io::Result<()> {
        let title = match (self.action.as_str(), self.dry_run) {
            ("group_unmount", true) => "Group unmount plan (dry-run)",
            ("group_unmount", false) => "Group unmount result",
            ("group_mount", true) => "Group mount plan (dry-run)",
            ("group_mount", false) => "Group mount result",
            _ => "Skill group action",
        };
        writeln!(w, "{title}")?;
        let groups = self
            .groups
            .iter()
            .map(|group| {
                format!(
                    "{} ({}, {} members)",
                    group.group_name, group.group_id, group.member_count
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        writeln!(w, "Groups: {groups}")?;
        render_target_table(w, ctx, &self.results)?;
        writeln!(
            w,
            "\nRequested: {}  Updated: {}  Errors: {}",
            self.requested_count, self.updated_count, self.error_count
        )?;
        if self.dry_run {
            let hint = if self.action == "group_unmount" {
                "run without --dry-run and pass --yes to apply"
            } else {
                "run without --dry-run to apply"
            };
            writeln!(w, "{}", kit::hint_line(hint))?;
        }
        Ok(())
    }

    fn to_json_data(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

impl Renderable for SkillBackupViewModel {
    fn render_human(&self, w: &mut dyn Write, ctx: &OutputContext) -> io::Result<()> {
        if self.items.is_empty() {
            writeln!(w, "No skills backed up.")?;
        } else {
            let mut table = kit::table(ctx);
            kit::header(
                &mut table,
                &["Name", "ID", "Source", "Display Path", "Backup State"],
            );
            for item in &self.items {
                table.add_row(vec![
                    Cell::new(&item.name),
                    Cell::new(kit::short_hash(&item.asset_id)),
                    Cell::new(&item.source_name),
                    Cell::new(&item.display_path),
                    Cell::new(item.backup_state.as_deref().unwrap_or("—")),
                ]);
            }
            writeln!(w, "{table}")?;
        }
        writeln!(
            w,
            "\nRequested: {}  Backed up: {}",
            self.requested_count, self.backed_up_count
        )
    }

    fn to_json_data(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

impl Renderable for SkillDeleteViewModel {
    fn render_human(&self, w: &mut dyn Write, _ctx: &OutputContext) -> io::Result<()> {
        if self.dry_run {
            writeln!(w, "Delete plan (dry-run)")?;
        } else {
            writeln!(w, "Deleted skill {}", self.asset_name)?;
        }
        writeln!(w, "Asset: {} ({})", self.asset_name, self.asset_id)?;
        writeln!(w, "Source: {} ({})", self.source_name, self.source_id)?;
        writeln!(w, "Display Path: {}", self.display_path)?;
        writeln!(w, "Enabled Mounts: {}", self.enabled_mounts.len())?;
        for mount in &self.enabled_mounts {
            writeln!(w, "- profile {} ({})", mount.profile_id, mount.asset_id)?;
        }
        if self.dry_run {
            if self.enabled_mounts.is_empty() {
                writeln!(w, "{}", kit::hint_line("run with --yes to delete"))?;
            } else {
                writeln!(
                    w,
                    "{}",
                    kit::hint_line("run with --yes --unmount to unmount and delete")
                )?;
            }
        }
        Ok(())
    }

    fn to_json_data(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

#[cfg(test)]
#[path = "skill_actions_tests.rs"]
mod tests;
