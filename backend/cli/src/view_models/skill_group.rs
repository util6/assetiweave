//! `aiwc skill group list / show` 双模式视图模型（#468）。
//!
//! 列表 JSON 载荷保持 `data` 为记录数组；详情 / 回执 JSON 为稳定对象载荷。
//! 人类模式输出紧凑摘要表格与同名冲突清单，绝不打印裸 JSON。

use crate::render::core::{OutputContext, Renderable};
use crate::render::kit::{self, Tone};
use asset_service::skills::AssetNameConflict;
use comfy_table::Cell;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{self, Write};

/// 资产分组动态规则投影。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillGroupRulesView {
    pub source_ids: Vec<String>,
    pub relative_path_globs: Vec<String>,
    pub name_contains: Option<String>,
}

/// 解析后的分组单个成员（含归属来源与资产 / 来源信息）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillGroupMemberView {
    pub asset_id: String,
    pub name: String,
    /// `manual` | `rule` | `manual_and_rule`
    pub origin: String,
    pub source_id: String,
    pub source_name: String,
    pub description: Option<String>,
    pub display_path: String,
}

/// 单个目标 Profile 上某资产分组的挂载覆盖率。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillGroupMountCoverageView {
    pub profile_id: String,
    pub profile_name: String,
    pub member_count: usize,
    pub mounted_count: usize,
    pub unmounted_count: usize,
    pub mounted_asset_ids: Vec<String>,
    pub unmounted_asset_ids: Vec<String>,
}

/// `aiwc skill group list` 单行记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillGroupListRow {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub color: String,
    pub enabled: bool,
    /// 手动归属成员数（`manual` + `manual_and_rule`）。
    pub manual_member_count: usize,
    /// 仅由规则解析得到的成员数（`rule`）。
    pub rule_member_count: usize,
    pub member_count: usize,
    pub mount_coverage: Option<SkillGroupMountCoverageView>,
}

/// `aiwc skill group list` 视图模型（JSON `data` 为记录数组）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillGroupListViewModel {
    pub rows: Vec<SkillGroupListRow>,
}

/// 分组详情视图（`group show`、`group member list` 与创建 / 更新回执复用）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillGroupDetailView {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub color: String,
    pub enabled: bool,
    pub rules: SkillGroupRulesView,
    pub manual_asset_ids: Vec<String>,
    pub member_count: usize,
    pub manual_member_count: usize,
    pub rule_member_count: usize,
    pub members: Vec<SkillGroupMemberView>,
    pub name_conflicts: Vec<AssetNameConflict>,
}

impl Renderable for SkillGroupListViewModel {
    fn render_human(&self, w: &mut dyn Write, ctx: &OutputContext) -> io::Result<()> {
        if self.rows.is_empty() {
            return writeln!(w, "No skill groups found.");
        }
        let has_coverage = self.rows.iter().any(|row| row.mount_coverage.is_some());
        let mut headers = vec![
            "Name",
            "ID",
            "Enabled",
            "Manual",
            "Rule",
            "Members",
            "Description",
        ];
        if has_coverage {
            headers.push("Coverage");
        }
        let mut table = kit::table(ctx);
        kit::header(&mut table, &headers);
        for row in &self.rows {
            let mut cells = vec![
                Cell::new(&row.name),
                Cell::new(&row.id),
                if row.enabled {
                    kit::status_cell("enabled", Tone::Ok)
                } else {
                    kit::status_cell("disabled", Tone::Warn)
                },
                Cell::new(row.manual_member_count.to_string()),
                Cell::new(row.rule_member_count.to_string()),
                Cell::new(row.member_count.to_string()),
                Cell::new(row.description.as_deref().unwrap_or("—")),
            ];
            if has_coverage {
                let coverage_text = row
                    .mount_coverage
                    .as_ref()
                    .map(|coverage| {
                        format!(
                            "{}/{} mounted ({})",
                            coverage.mounted_count, coverage.member_count, coverage.profile_name
                        )
                    })
                    .unwrap_or_else(|| "—".to_string());
                cells.push(Cell::new(coverage_text));
            }
            table.add_row(cells);
        }
        writeln!(w, "{table}")?;
        writeln!(w, "\nTotal: {} skill groups", self.rows.len())
    }

    fn to_json_data(&self) -> Value {
        serde_json::to_value(&self.rows).unwrap_or(Value::Null)
    }
}

impl SkillGroupDetailView {
    /// 写入分组摘要、规则、成员表与同名冲突（供 `show` 与写回执共用）。
    pub fn render_body(&self, w: &mut dyn Write, ctx: &OutputContext) -> io::Result<()> {
        writeln!(w, "Skill group: {} ({})", self.name, self.id)?;
        writeln!(
            w,
            "Status: {}",
            if self.enabled { "enabled" } else { "disabled" }
        )?;
        writeln!(
            w,
            "Description: {}",
            self.description.as_deref().unwrap_or("—")
        )?;
        writeln!(w, "Color: {}", self.color)?;
        writeln!(w, "Rules:")?;
        writeln!(w, "  Sources: {}", list_or_none(&self.rules.source_ids))?;
        writeln!(
            w,
            "  Globs: {}",
            list_or_none(&self.rules.relative_path_globs)
        )?;
        writeln!(
            w,
            "  Name contains: {}",
            self.rules.name_contains.as_deref().unwrap_or("—")
        )?;
        writeln!(
            w,
            "Members: {} total ({} manual / {} rule)",
            self.member_count, self.manual_member_count, self.rule_member_count
        )?;
        if self.members.is_empty() {
            writeln!(w, "No members resolved.")?;
        } else {
            let mut table = kit::table(ctx);
            kit::header(
                &mut table,
                &["Name", "Asset ID", "Origin", "Source", "Description"],
            );
            for member in &self.members {
                table.add_row(vec![
                    Cell::new(&member.name),
                    Cell::new(&member.asset_id),
                    Cell::new(&member.origin),
                    Cell::new(&member.source_name),
                    Cell::new(member.description.as_deref().unwrap_or("—")),
                ]);
            }
            writeln!(w, "{table}")?;
        }
        writeln!(w)?;
        render_name_conflicts(w, &self.name_conflicts, ctx)
    }
}

impl Renderable for SkillGroupDetailView {
    fn render_human(&self, w: &mut dyn Write, ctx: &OutputContext) -> io::Result<()> {
        self.render_body(w, ctx)
    }

    fn to_json_data(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// 渲染同名冲突清单表格；无冲突时输出明确提示。
pub fn render_name_conflicts(
    w: &mut dyn Write,
    conflicts: &[AssetNameConflict],
    ctx: &OutputContext,
) -> io::Result<()> {
    if conflicts.is_empty() {
        return writeln!(w, "Name conflicts: none");
    }
    writeln!(
        w,
        "Name conflicts: {} (cannot be mounted until resolved)",
        conflicts.len()
    )?;
    let mut table = kit::table(ctx);
    kit::header(&mut table, &["Link Name", "Asset ID", "Name", "Source"]);
    for conflict in conflicts {
        for member in &conflict.members {
            table.add_row(vec![
                Cell::new(&conflict.link_name),
                Cell::new(&member.asset_id),
                Cell::new(&member.name),
                Cell::new(&member.source_name),
            ]);
        }
    }
    writeln!(w, "{table}")
}

/// 逗号分隔展示列表；空列表回退为 `—`。
pub fn list_or_none(items: &[String]) -> String {
    if items.is_empty() {
        "—".to_string()
    } else {
        items.join(", ")
    }
}
