//! `aiwc skill group create / update / delete / member add|remove|set` 写回执视图（#468）。
//!
//! 所有回执均实现 [`Renderable`]：JSON 模式为稳定对象载荷，人类模式为紧凑摘要 +
//! 同名冲突表格，避免直接打印裸 JSON。

use super::skill_group::{render_name_conflicts, SkillGroupDetailView};
use crate::render::core::{OutputContext, Renderable};
use asset_service::skills::AssetNameConflict;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{self, Write};

/// 成员变更回执中的 Skill 引用摘要。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillRefSummaryView {
    pub asset_id: String,
    pub name: String,
    pub source_id: String,
    pub source_name: String,
}

/// `group create` / `group update` 回执（分组详情 + 同名冲突）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillGroupWriteViewModel {
    /// `create` 或 `update`
    pub operation: String,
    pub group: SkillGroupDetailView,
    pub name_conflicts: Vec<AssetNameConflict>,
}

impl Renderable for SkillGroupWriteViewModel {
    fn render_human(&self, w: &mut dyn Write, ctx: &OutputContext) -> io::Result<()> {
        let verb = match self.operation.as_str() {
            "create" => "Created",
            "update" => "Updated",
            _ => "Saved",
        };
        writeln!(w, "{} skill group: {}", verb, self.group.name)?;
        writeln!(w)?;
        self.group.render_body(w, ctx)
    }

    fn to_json_data(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// `group delete` 预览 / 删除回执。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillGroupDeleteViewModel {
    pub dry_run: bool,
    pub deleted: bool,
    pub group: SkillGroupDetailView,
}

impl Renderable for SkillGroupDeleteViewModel {
    fn render_human(&self, w: &mut dyn Write, ctx: &OutputContext) -> io::Result<()> {
        if self.deleted {
            return writeln!(
                w,
                "Deleted skill group: {} ({})",
                self.group.name, self.group.id
            );
        }
        writeln!(
            w,
            "Deletion preview: skill group '{}' ({}) — no changes made; pass --yes to delete.",
            self.group.name, self.group.id
        )?;
        writeln!(w)?;
        self.group.render_body(w, ctx)
    }

    fn to_json_data(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// `group member add` 回执。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillGroupMemberAddViewModel {
    pub group_id: String,
    pub added: Vec<SkillRefSummaryView>,
    pub already_present: Vec<SkillRefSummaryView>,
    pub name_conflicts: Vec<AssetNameConflict>,
}

impl Renderable for SkillGroupMemberAddViewModel {
    fn render_human(&self, w: &mut dyn Write, ctx: &OutputContext) -> io::Result<()> {
        writeln!(
            w,
            "Added {} member(s) to skill group {} (already present: {}).",
            self.added.len(),
            self.group_id,
            self.already_present.len()
        )?;
        write_ref_list(w, "Added", &self.added)?;
        write_ref_list(w, "Already present", &self.already_present)?;
        writeln!(w)?;
        render_name_conflicts(w, &self.name_conflicts, ctx)
    }

    fn to_json_data(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// `group member remove` 回执。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillGroupMemberRemoveViewModel {
    pub group_id: String,
    pub removed: Vec<SkillRefSummaryView>,
    pub not_present: Vec<SkillRefSummaryView>,
    pub name_conflicts: Vec<AssetNameConflict>,
}

impl Renderable for SkillGroupMemberRemoveViewModel {
    fn render_human(&self, w: &mut dyn Write, ctx: &OutputContext) -> io::Result<()> {
        writeln!(
            w,
            "Removed {} member(s) from skill group {} (not present: {}).",
            self.removed.len(),
            self.group_id,
            self.not_present.len()
        )?;
        write_ref_list(w, "Removed", &self.removed)?;
        write_ref_list(w, "Not present", &self.not_present)?;
        writeln!(w)?;
        render_name_conflicts(w, &self.name_conflicts, ctx)
    }

    fn to_json_data(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// `group member set` 回执。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillGroupMemberSetViewModel {
    pub group_id: String,
    pub added: Vec<SkillRefSummaryView>,
    pub removed: Vec<SkillRefSummaryView>,
    pub unchanged: Vec<SkillRefSummaryView>,
    pub name_conflicts: Vec<AssetNameConflict>,
}

impl Renderable for SkillGroupMemberSetViewModel {
    fn render_human(&self, w: &mut dyn Write, ctx: &OutputContext) -> io::Result<()> {
        writeln!(
            w,
            "Set manual members for skill group {} (added: {}, removed: {}, unchanged: {}).",
            self.group_id,
            self.added.len(),
            self.removed.len(),
            self.unchanged.len()
        )?;
        write_ref_list(w, "Added", &self.added)?;
        write_ref_list(w, "Removed", &self.removed)?;
        write_ref_list(w, "Unchanged", &self.unchanged)?;
        writeln!(w)?;
        render_name_conflicts(w, &self.name_conflicts, ctx)
    }

    fn to_json_data(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

fn write_ref_list(w: &mut dyn Write, label: &str, items: &[SkillRefSummaryView]) -> io::Result<()> {
    let rendered = items
        .iter()
        .map(|item| format!("{} ({}, {})", item.name, item.asset_id, item.source_name))
        .collect::<Vec<_>>()
        .join(", ");
    let rendered = if rendered.is_empty() {
        "—".to_string()
    } else {
        rendered
    };
    writeln!(w, "  {label} ({}): {}", items.len(), rendered)
}
