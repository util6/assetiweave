//! `aiwc skill list` 双模式视图（#462 / #464）。
//!
//! JSON 载荷保持 `data` 为记录数组，每条记录字段稳定；人类模式输出摘要表格。

use crate::render::core::{OutputContext, Renderable};
use crate::render::kit;
use comfy_table::Cell;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{self, Write};

/// Skill 所属资产分组摘要。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillGroupRefView {
    pub id: String,
    pub name: String,
}

/// Skill 已挂载目标 Profile 摘要（仅启用中的受管挂载）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillMountedProfileView {
    pub id: String,
    pub name: String,
    pub enabled: bool,
}

/// 单条 Skill 列表记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillListRow {
    pub id: String,
    #[serde(default)]
    pub slug: String,
    pub name: String,
    #[serde(default)]
    pub invocation_mode: String,
    pub source_id: String,
    pub source_name: String,
    #[serde(default)]
    pub description: Option<String>,
    pub display_path: String,
    #[serde(default)]
    pub groups: Vec<SkillGroupRefView>,
    #[serde(default)]
    pub mounted_profiles: Vec<SkillMountedProfileView>,
}

/// `aiwc skill list` 视图模型。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillListViewModel {
    pub rows: Vec<SkillListRow>,
}

impl Renderable for SkillListViewModel {
    fn render_human(&self, w: &mut dyn Write, ctx: &OutputContext) -> io::Result<()> {
        if self.rows.is_empty() {
            return writeln!(w, "No skills found in the catalog.");
        }
        let mut table = kit::table(ctx);
        kit::header(
            &mut table,
            &["Name", "ID", "Source", "Description", "Groups", "Mounts"],
        );
        for row in &self.rows {
            let groups = join_labels(row.groups.iter().map(|group| group.name.as_str()));
            let mounts = join_labels(
                row.mounted_profiles
                    .iter()
                    .map(|profile| profile.name.as_str()),
            );
            table.add_row(vec![
                Cell::new(&row.name),
                Cell::new(kit::short_hash(&row.id)),
                Cell::new(&row.source_name),
                Cell::new(row.description.as_deref().unwrap_or("—")),
                Cell::new(groups),
                Cell::new(mounts),
            ]);
        }
        writeln!(w, "{table}")?;
        writeln!(w, "\nTotal: {} skills", self.rows.len())
    }

    fn to_json_data(&self) -> Value {
        serde_json::to_value(&self.rows).unwrap_or(Value::Null)
    }
}

fn join_labels<'a>(labels: impl Iterator<Item = &'a str>) -> String {
    let collected = labels
        .map(str::trim)
        .filter(|label| !label.is_empty())
        .collect::<Vec<_>>();
    if collected.is_empty() {
        "—".to_string()
    } else {
        collected.join(", ")
    }
}

#[cfg(test)]
#[path = "skill_tests.rs"]
mod tests;
