use super::storage::MemoryStorage;
use crate::model::{MemoryTreeNode, NodeStatus, ProjectMemoryState, RecentMemoryState};
use std::path::PathBuf;

fn format_turn_timestamp(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(trimmed) {
        return dt.format("%Y-%m-%d %H:%M").to_string();
    }
    if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%d %H:%M:%S") {
        return dt.format("%Y-%m-%d %H:%M").to_string();
    }
    if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%d %H:%M") {
        return dt.format("%Y-%m-%d %H:%M").to_string();
    }
    if trimmed.len() >= 16 && trimmed.chars().nth(10) == Some('T') {
        let date_part = &trimmed[..10];
        let time_part = &trimmed[11..16];
        return format!("{} {}", date_part, time_part);
    }
    trimmed.to_string()
}

fn push_non_empty_subline(out: &mut String, label: &str, value: Option<&str>) {
    if let Some(text) = value.map(str::trim).filter(|s| !s.is_empty()) {
        out.push_str(&format!("  - {label}：{text}\n"));
    }
}

fn format_topic_header(topic_display: &str, description: Option<&str>) -> String {
    let mut out = format!("\n### 🏷️ Topic: {}\n", topic_display);
    if let Some(desc) = description.map(str::trim).filter(|s| !s.is_empty()) {
        out.push_str(&format!("> {desc}\n"));
    }
    out
}

fn format_node_line(node: &MemoryTreeNode) -> String {
    let check = match node.status {
        NodeStatus::Completed => "- [x]",
        _ => "- [ ]",
    };
    let ts_prefix = match &node.turn_started_at {
        Some(raw) if !raw.trim().is_empty() => format!("[{}] ", format_turn_timestamp(raw)),
        _ => String::new(),
    };
    let kind_prefix = match node.kind {
        Some(kind) => format!("[{}] ", kind.label_zh()),
        None => String::new(),
    };
    let parent_suffix = match &node.parent_id {
        Some(pid) if !pid.trim().is_empty() => format!(" *(承接自 [{}])*", pid.trim()),
        _ => String::new(),
    };
    let mut out = format!(
        "{} [{}](aiwc://session/{}/turn/{}): {}{}{}{}\n",
        check,
        node.id,
        node.short_id(),
        node.turn_index,
        ts_prefix,
        kind_prefix,
        node.summary,
        parent_suffix
    );
    push_non_empty_subline(&mut out, "前因", node.context.as_deref());
    if node.status == NodeStatus::Unexplored {
        if let Some(todo) = &node.todo {
            push_non_empty_subline(&mut out, "搁置", Some(todo.why_pending.as_str()));
            push_non_empty_subline(&mut out, "下一步", Some(todo.next_step.as_str()));
        }
    } else {
        push_non_empty_subline(&mut out, "依据", node.detail.as_deref());
        push_non_empty_subline(&mut out, "结论", node.status_reason.as_deref());
    }
    out
}

/// Pure function that projects a `ProjectMemoryState` into markdown format.
pub fn project_state_to_markdown(state: &ProjectMemoryState) -> String {
    let mut md = String::new();
    md.push_str("---\n");
    md.push_str(&format!("project_path: {}\n", state.project_slug));
    md.push_str(&format!("updated_at: {}\n", state.updated_at));
    md.push_str("---\n\n");
    md.push_str(&format!("# 项目记忆: {}\n\n", state.project_slug));

    // Sort topic keys deterministically
    let mut topic_keys: Vec<&String> = state.topic_trees.keys().collect();
    topic_keys.sort();

    md.push_str("## 🍂 待探索的悬空叶子节点 (Unexplored Branches)\n");
    let mut has_unexplored = false;
    for key in &topic_keys {
        if let Some(tree) = state.topic_trees.get(*key) {
            let unex_nodes = tree.active_unexplored_nodes();
            if !unex_nodes.is_empty() {
                has_unexplored = true;
                let topic_display = if tree.topic_name.is_empty() {
                    &tree.topic_id
                } else {
                    &tree.topic_name
                };
                md.push_str(&format_topic_header(
                    topic_display,
                    tree.description.as_deref(),
                ));
                for node in unex_nodes {
                    md.push_str(&format_node_line(node));
                }
            }
        }
    }
    if !has_unexplored {
        md.push_str("- 暂无待探索分支\n");
    }
    md.push('\n');

    md.push_str("## ✅ 已完成的闭环任务 (Completed Tasks)\n");
    let mut has_completed = false;
    for key in &topic_keys {
        if let Some(tree) = state.topic_trees.get(*key) {
            let comp_nodes = tree.completed_nodes();
            if !comp_nodes.is_empty() {
                has_completed = true;
                let topic_display = if tree.topic_name.is_empty() {
                    &tree.topic_id
                } else {
                    &tree.topic_name
                };
                md.push_str(&format_topic_header(
                    topic_display,
                    tree.description.as_deref(),
                ));
                for node in comp_nodes {
                    md.push_str(&format_node_line(node));
                }
            }
        }
    }
    if !has_completed {
        md.push_str("- 暂无已完成任务\n");
    }

    md
}

/// Pure function that projects a `RecentMemoryState` into markdown format.
pub fn recent_state_to_markdown(state: &RecentMemoryState) -> String {
    let mut md = String::new();
    md.push_str("# 近期研发进展与待探索分支 (Recent Work & Unexplored Branches)\n\n");

    if state.projects.is_empty() {
        md.push_str("- 暂无近期项目记录\n");
        return md;
    }

    let mut project_keys: Vec<&String> = state.projects.keys().collect();
    project_keys.sort();

    for (idx, proj_key) in project_keys.iter().enumerate() {
        if let Some(proj) = state.projects.get(*proj_key) {
            md.push_str(&format!("## 项目: {}\n\n", proj.project_slug));

            let mut topic_keys: Vec<&String> = proj.topic_trees.keys().collect();
            topic_keys.sort();

            md.push_str("### 🍂 待探索的悬空叶子节点 (Unexplored Branches)\n");
            let mut has_unexplored = false;
            for t_key in &topic_keys {
                if let Some(tree) = proj.topic_trees.get(*t_key) {
                    let unex_nodes = tree.active_unexplored_nodes();
                    if !unex_nodes.is_empty() {
                        has_unexplored = true;
                        let topic_display = if tree.topic_name.is_empty() {
                            &tree.topic_id
                        } else {
                            &tree.topic_name
                        };
                        md.push_str(&format_topic_header(
                            topic_display,
                            tree.description.as_deref(),
                        ));
                        for node in unex_nodes {
                            md.push_str(&format_node_line(node));
                        }
                    }
                }
            }
            if !has_unexplored {
                md.push_str("- 无待探索分支\n");
            }
            md.push('\n');

            md.push_str("### ✅ 已完成的闭环任务 (Completed Tasks)\n");
            let mut has_completed = false;
            for t_key in &topic_keys {
                if let Some(tree) = proj.topic_trees.get(*t_key) {
                    let comp_nodes = tree.completed_nodes();
                    if !comp_nodes.is_empty() {
                        has_completed = true;
                        let topic_display = if tree.topic_name.is_empty() {
                            &tree.topic_id
                        } else {
                            &tree.topic_name
                        };
                        md.push_str(&format_topic_header(
                            topic_display,
                            tree.description.as_deref(),
                        ));
                        for node in comp_nodes {
                            md.push_str(&format_node_line(node));
                        }
                    }
                }
            }
            if !has_completed {
                md.push_str("- 无已完成任务\n");
            }

            if idx + 1 < project_keys.len() {
                md.push('\n');
            }
        }
    }

    md
}

/// One-way sync helper: projects `ProjectMemoryState` to `projects/<slug>.md` atomically.
pub fn sync_project_markdown(
    storage: &MemoryStorage,
    state: &ProjectMemoryState,
) -> std::io::Result<PathBuf> {
    let md = project_state_to_markdown(state);
    let rel_path = format!("projects/{}.md", state.project_slug);
    storage.write_markdown_atomic(rel_path, &md)
}

#[cfg(test)]
#[path = "projection_tests.rs"]
mod tests;
