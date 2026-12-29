use chrono::Utc;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Status of a node within the multi-branch memory topic tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NodeStatus {
    Completed,
    Continued,
    Unexplored,
    Dismissed,
}

impl NodeStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Continued => "continued",
            Self::Unexplored => "unexplored",
            Self::Dismissed => "dismissed",
        }
    }

    /// Check whether this status can be explicitly assigned in commits or status updates.
    /// `Continued` is deprecated as a business state and cannot be assigned.
    pub fn is_assignable(&self) -> bool {
        !matches!(self, Self::Continued)
    }
}

impl std::fmt::Display for NodeStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

impl std::str::FromStr for NodeStatus {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "completed" => Ok(Self::Completed),
            "continued" => Ok(Self::Continued),
            "unexplored" => Ok(Self::Unexplored),
            "dismissed" => Ok(Self::Dismissed),
            other => Err(format!("unknown node status: {}", other)),
        }
    }
}

/// Orthogonal semantic classification of a memory node.
/// Deliberately excludes `Todo`: active Todo items are defined purely by `status == Unexplored`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MemoryNodeKind {
    Task,
    Decision,
    Pitfall,
}

impl MemoryNodeKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Task => "task",
            Self::Decision => "decision",
            Self::Pitfall => "pitfall",
        }
    }

    pub fn label_zh(&self) -> &'static str {
        match self {
            Self::Task => "任务",
            Self::Decision => "决策",
            Self::Pitfall => "避坑",
        }
    }
}

/// Live-reality verification verdict reserved for M2 (`memory.todo_refresh`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TodoVerdict {
    #[default]
    Unverified,
    Actionable,
    AlreadyDone,
    Obsolete,
}

/// Permanent optional action block attached to a node.
/// M1 always writes `verdict = Unverified`; M2 populates live-code verdicts without auto-mutating `status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MemoryNodeTodo {
    pub why_pending: String,
    pub next_step: String,
    #[serde(default)]
    pub verdict: TodoVerdict,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reality_note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_git_head: Option<String>,
}

/// A single node in a technical topic tree, representing an explored or unexplored turn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MemoryTreeNode {
    /// Normalized node identifier `<short_id>#T<turn>` or `<short_id>#T<turn>.<sub_index>`.
    pub id: String,
    #[serde(default)]
    pub parent_id: Option<String>,
    pub topic_id: String,
    pub summary: String,
    pub status: NodeStatus,
    pub source_session_id: String,
    pub turn_index: u32,
    #[serde(default)]
    pub turn_started_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<MemoryNodeKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_by_session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub todo: Option<MemoryNodeTodo>,
    pub created_at: String,
    pub updated_at: String,
}

impl MemoryTreeNode {
    /// Format a normalized node ID from session short_id, turn number and optional sub-index.
    pub fn format_id(short_id: &str, turn: u32, sub_index: Option<u32>) -> String {
        match sub_index {
            Some(sub) => format!("{short_id}#T{turn}.{sub}"),
            None => format!("{short_id}#T{turn}"),
        }
    }

    /// Parse a node ID into `(short_id, turn_index, Option<sub_index>)`.
    pub fn parse_id(id: &str) -> Option<(String, u32, Option<u32>)> {
        let (short_id, rest) = id.split_once("#T")?;
        if short_id.is_empty() || rest.is_empty() {
            return None;
        }
        if let Some((turn_str, sub_str)) = rest.split_once('.') {
            let turn: u32 = turn_str.parse().ok()?;
            let sub: u32 = sub_str.parse().ok()?;
            Some((short_id.to_string(), turn, Some(sub)))
        } else {
            let turn: u32 = rest.parse().ok()?;
            Some((short_id.to_string(), turn, None))
        }
    }

    /// Extract the short session identifier.
    pub fn short_id(&self) -> String {
        if let Some((short, _, _)) = Self::parse_id(&self.id) {
            short
        } else {
            self.source_session_id.chars().take(8).collect::<String>()
        }
    }
}

/// A named technical topic tree organizing related memory nodes into an inheritance hierarchy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TopicTree {
    pub topic_id: String,
    pub topic_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub root_node_ids: Vec<String>,
    #[serde(default)]
    pub nodes: HashMap<String, MemoryTreeNode>,
}

impl TopicTree {
    pub fn new(topic_id: impl Into<String>, topic_name: impl Into<String>) -> Self {
        Self {
            topic_id: topic_id.into(),
            topic_name: topic_name.into(),
            description: None,
            root_node_ids: Vec::new(),
            nodes: HashMap::new(),
        }
    }

    pub fn insert_node(&mut self, node: MemoryTreeNode, is_root: bool) {
        let id = node.id.clone();
        if is_root && !self.root_node_ids.contains(&id) {
            self.root_node_ids.push(id.clone());
        }
        self.nodes.insert(id, node);
    }

    /// Check whether an unexplored node in this topic tree is ablated by child exploration.
    pub fn is_node_ablated(&self, node_id: &str) -> bool {
        is_node_ablated(node_id, &self.nodes)
    }

    /// Returns active unexplored frontier nodes in deterministic ID order.
    /// Ablated nodes (superseded by non-dismissed children) and dismissed nodes are excluded.
    pub fn active_unexplored_nodes(&self) -> Vec<&MemoryTreeNode> {
        let mut list: Vec<&MemoryTreeNode> = self
            .nodes
            .values()
            .filter(|n| n.status == NodeStatus::Unexplored && !self.is_node_ablated(&n.id))
            .collect();
        list.sort_by(|a, b| a.id.cmp(&b.id));
        list
    }

    /// Returns completed milestone nodes in deterministic ID order.
    pub fn completed_nodes(&self) -> Vec<&MemoryTreeNode> {
        let mut list: Vec<&MemoryTreeNode> = self
            .nodes
            .values()
            .filter(|n| n.status == NodeStatus::Completed)
            .collect();
        list.sort_by(|a, b| a.id.cmp(&b.id));
        list
    }
}

/// Pure deduction function for tree structure ablation.
///
/// An `unexplored` node is ablated (superseded by child exploration) if and only if
/// there exists at least one direct child (`child.parent_id == Some(node_id)`) whose
/// status is NOT `dismissed`.
///
/// If all direct children are `dismissed` (e.g. Cleared false positives), the unexplored node
/// is NOT ablated and automatically recovers as an active frontier todo item.
/// `completed` and `dismissed` nodes are never considered ablated.
pub fn is_node_ablated(node_id: &str, nodes: &HashMap<String, MemoryTreeNode>) -> bool {
    let Some(node) = nodes.get(node_id) else {
        return false;
    };
    if node.status != NodeStatus::Unexplored {
        return false;
    }
    nodes.values().any(|child| {
        child.parent_id.as_deref() == Some(node_id) && child.status != NodeStatus::Dismissed
    })
}

/// The complete state of a project's memory, containing multi-branch topic trees and session watermarks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectMemoryState {
    pub project_slug: String,
    #[serde(default)]
    pub topic_trees: HashMap<String, TopicTree>,
    #[serde(default)]
    pub session_watermarks: HashMap<String, u32>,
    pub updated_at: String,
}

impl ProjectMemoryState {
    pub fn new(project_slug: impl Into<String>) -> Self {
        Self {
            project_slug: project_slug.into(),
            topic_trees: HashMap::new(),
            session_watermarks: HashMap::new(),
            updated_at: Utc::now().to_rfc3339(),
        }
    }

    /// 会话已处理到的轮次水位。
    ///
    /// 持久化优先以完整 `session_id` 存储，读取时先精确匹配完整 ID，
    /// 再兼容历史 8 位短 ID 遗留键（绝不串号匹配另一条完整会话 ID）。
    pub fn get_watermark(&self, session_id: &str) -> Option<u32> {
        super::watermarks::lookup_watermark_in_index(&self.session_watermarks, session_id)
    }

    pub fn set_watermark(&mut self, session_id: impl Into<String>, turn: u32) {
        self.session_watermarks
            .entry(session_id.into())
            .and_modify(|w| *w = (*w).max(turn))
            .or_insert(turn);
        self.updated_at = Utc::now().to_rfc3339();
    }

    /// 把同一项目的历史累计状态无损合并进当前状态。
    ///
    /// 便携路径锚点折叠引入前，同一项目可能落成多个 slug 状态文件；合并时遵循
    /// 累计真源不可毁灭原则：
    /// 1. 主题按 `topic_id`、分支按 `node.id` 增量补齐，缺的一律补齐；
    /// 2. 同一节点两侧都存在时取「状态更靠后」或「`updated_at` 更新」的一侧，
    ///    但绝不把 `completed` / `dismissed` / `continued` 退回 `unexplored`，
    ///    也绝不因为一侧缺失而丢掉另一侧的悬空分支；
    /// 3. 会话水位取两者最大值，`updated_at` 取较新者。
    pub fn merge_legacy(&mut self, legacy: ProjectMemoryState) {
        for (topic_id, legacy_tree) in legacy.topic_trees {
            let tree = self
                .topic_trees
                .entry(topic_id)
                .or_insert_with(|| TopicTree {
                    topic_id: legacy_tree.topic_id.clone(),
                    topic_name: legacy_tree.topic_name.clone(),
                    description: legacy_tree.description.clone(),
                    root_node_ids: Vec::new(),
                    nodes: HashMap::new(),
                });
            if tree.topic_name.trim().is_empty() && !legacy_tree.topic_name.trim().is_empty() {
                tree.topic_name = legacy_tree.topic_name.clone();
            }
            if tree
                .description
                .as_deref()
                .map(|s| s.trim().is_empty())
                .unwrap_or(true)
            {
                if let Some(desc) = legacy_tree
                    .description
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    tree.description = Some(desc.to_string());
                }
            }
            for root_id in legacy_tree.root_node_ids {
                if !tree.root_node_ids.contains(&root_id) {
                    tree.root_node_ids.push(root_id);
                }
            }
            for (node_id, legacy_node) in legacy_tree.nodes {
                match tree.nodes.entry(node_id) {
                    std::collections::hash_map::Entry::Vacant(slot) => {
                        slot.insert(legacy_node);
                    }
                    std::collections::hash_map::Entry::Occupied(mut slot) => {
                        if is_newer_node(slot.get(), &legacy_node) {
                            let previous = slot.insert(legacy_node);
                            fill_missing_node_metadata(slot.get_mut(), &previous);
                        } else {
                            fill_missing_node_metadata(slot.get_mut(), &legacy_node);
                        }
                    }
                }
            }
        }

        for (session_id, watermark) in legacy.session_watermarks {
            self.session_watermarks
                .entry(session_id)
                .and_modify(|current| *current = (*current).max(watermark))
                .or_insert(watermark);
        }

        if legacy.updated_at > self.updated_at {
            self.updated_at = legacy.updated_at;
        }
    }

    /// Apply an evolution commit payload to this project memory state.
    pub fn apply_evolution(
        &mut self,
        payload: TopicEvolutionCommitPayload,
    ) -> Result<MemoryCommitResult, String> {
        if !payload.new_node.status.is_assignable() {
            return Err("node status 'continued' is deprecated and cannot be assigned; only unexplored, completed, and dismissed are allowed".to_string());
        }
        if let Some(parent_status) = payload.parent_new_status {
            if !parent_status.is_assignable() {
                return Err("parent node status 'continued' is deprecated and cannot be assigned; only unexplored, completed, and dismissed are allowed".to_string());
            }
        }
        for sibling in &payload.unexplored_siblings {
            if !sibling.status.is_assignable() {
                return Err("unexplored sibling status 'continued' is deprecated and cannot be assigned; only unexplored, completed, and dismissed are allowed".to_string());
            }
        }

        let now = Utc::now().to_rfc3339();

        let topic_name = payload
            .topic_name
            .clone()
            .unwrap_or_else(|| payload.topic_id.clone());
        let tree = self
            .topic_trees
            .entry(payload.topic_id.clone())
            .or_insert_with(|| TopicTree::new(&payload.topic_id, topic_name));

        if let Some(ref name) = payload.topic_name {
            if !name.is_empty() {
                tree.topic_name = name.clone();
            }
        }
        if let Some(ref desc) = payload.topic_description {
            let trimmed = desc.trim();
            if !trimmed.is_empty() {
                tree.description = Some(trimmed.to_string());
            }
        }

        // 1. If parent node ID is specified, verify existence and optionally update parent status
        if let Some(ref parent_id) = payload.parent_node_id {
            let parent = tree
                .nodes
                .get_mut(parent_id)
                .ok_or_else(|| format!("parent node not found in topic tree: {parent_id}"))?;
            if let Some(new_status) = payload.parent_new_status {
                parent.status = new_status;
            }
            parent.updated_at = now.clone();
        }

        // 2. Mount new node
        let mut new_node = payload.new_node;
        if new_node.parent_id.is_none() && payload.parent_node_id.is_some() {
            new_node.parent_id = payload.parent_node_id.clone();
        }
        let is_root = new_node.parent_id.is_none();
        let committed_node_id = new_node.id.clone();
        tree.insert_node(new_node.clone(), is_root);

        // 3. Mount unexplored siblings, protecting nodes already continued, completed, or dismissed
        let mut unexplored_node_ids = Vec::new();
        for mut sibling in payload.unexplored_siblings {
            if let Some(existing) = tree.nodes.get(&sibling.id) {
                if existing.status == NodeStatus::Continued
                    || existing.status == NodeStatus::Completed
                    || existing.status == NodeStatus::Dismissed
                {
                    continue;
                }
            }
            sibling.status = NodeStatus::Unexplored;
            if sibling.parent_id.is_none() {
                sibling.parent_id = payload.parent_node_id.clone();
            }
            let sib_is_root = sibling.parent_id.is_none();
            unexplored_node_ids.push(sibling.id.clone());
            tree.insert_node(sibling, sib_is_root);
        }

        // 4. Update session watermark monotonically
        self.session_watermarks
            .entry(new_node.source_session_id.clone())
            .and_modify(|w| *w = (*w).max(new_node.turn_index))
            .or_insert(new_node.turn_index);
        self.updated_at = now.clone();

        Ok(MemoryCommitResult {
            project_slug: payload.project_slug,
            topic_id: payload.topic_id,
            committed_node_id,
            parent_node_id: payload.parent_node_id,
            unexplored_node_ids,
            updated_at: self.updated_at.clone(),
        })
    }
}

/// 合并历史状态时判断「哪一侧节点更可信」。
///
/// 优先保留已经推进过的状态（非 `unexplored`），其次比较 `updated_at`；
/// 这样可以避免历史文件把已闭环/已废弃的节点重新变回悬空分支。
fn is_newer_node(existing: &MemoryTreeNode, legacy: &MemoryTreeNode) -> bool {
    let existing_progressed = existing.status != NodeStatus::Unexplored;
    let legacy_progressed = legacy.status != NodeStatus::Unexplored;
    match (existing_progressed, legacy_progressed) {
        (false, true) => true,
        (true, false) => false,
        _ => legacy.updated_at > existing.updated_at,
    }
}

fn fill_missing_node_metadata(winner: &mut MemoryTreeNode, other: &MemoryTreeNode) {
    if winner.kind.is_none() {
        winner.kind = other.kind;
    }
    if winner.context.is_none() {
        winner.context = other.context.clone();
    }
    if winner.detail.is_none() {
        winner.detail = other.detail.clone();
    }
    if winner.status == other.status {
        if winner.status_reason.is_none() {
            winner.status_reason = other.status_reason.clone();
        }
        if winner.resolved_by_session_id.is_none() {
            winner.resolved_by_session_id = other.resolved_by_session_id.clone();
        }
    }
    if winner.status == NodeStatus::Unexplored && winner.todo.is_none() {
        winner.todo = other.todo.clone();
    }
}

/// The aggregated state of recent memory across active projects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RecentMemoryState {
    #[serde(default)]
    pub projects: HashMap<String, ProjectMemoryState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_hours: Option<i64>,
    pub updated_at: String,
}

impl Default for RecentMemoryState {
    fn default() -> Self {
        Self::new()
    }
}

impl RecentMemoryState {
    pub fn new() -> Self {
        Self {
            projects: HashMap::new(),
            window_hours: None,
            updated_at: Utc::now().to_rfc3339(),
        }
    }

    pub fn upsert_project(&mut self, project: ProjectMemoryState) {
        self.projects.insert(project.project_slug.clone(), project);
        self.updated_at = Utc::now().to_rfc3339();
    }
}

/// Input payload to commit an evolution turn onto a project's memory topic tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TopicEvolutionCommitPayload {
    pub project_slug: String,
    pub topic_id: String,
    #[serde(default)]
    pub topic_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic_description: Option<String>,
    #[serde(default)]
    pub parent_node_id: Option<String>,
    #[serde(default)]
    pub parent_new_status: Option<NodeStatus>,
    pub new_node: MemoryTreeNode,
    #[serde(default)]
    pub unexplored_siblings: Vec<MemoryTreeNode>,
}

/// Result returned after successfully committing an evolution turn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MemoryCommitResult {
    pub project_slug: String,
    pub topic_id: String,
    pub committed_node_id: String,
    #[serde(default)]
    pub parent_node_id: Option<String>,
    #[serde(default)]
    pub unexplored_node_ids: Vec<String>,
    pub updated_at: String,
}

#[cfg(test)]
#[path = "tree_tests.rs"]
mod tests;
