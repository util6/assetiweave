use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub mod batch;
pub mod coverage;
pub mod evidence;
pub mod generation;
pub mod global;
pub mod global_consolidation;
pub mod last_sync;
pub mod project;
pub mod project_consolidation;
pub mod recent_snapshot;
pub mod session;
pub mod slug;
pub mod tree;
pub mod watermarks;
pub mod work_order;
pub mod worktree_fold;

pub use batch::*;
pub use coverage::*;
pub use evidence::*;
pub use generation::*;
pub use global::*;
pub use global_consolidation::*;
pub use last_sync::*;
pub use project::*;
pub use project_consolidation::*;
pub use recent_snapshot::*;
pub use session::*;
pub use slug::*;
pub use tree::*;
pub use watermarks::*;
pub use work_order::*;
pub use worktree_fold::*;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SourceAvailability {
    Available,
    PartiallyUnavailable,
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MemoryRecordKind {
    Session,
    Web,
}

impl MemoryRecordKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Session => "session",
            Self::Web => "web",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryRecallTurnRef {
    pub record_kind: MemoryRecordKind,
    pub source_id: String,
    pub session_id: String,
    pub session_title: String,
    pub project_path: Option<String>,
    /// 召回单元直接由轮次主键定位。
    pub turn_id: String,
    /// 轮次在会话内的序号（从 0 开始）。
    pub turn_index: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MemoryRecallSearchHit {
    pub record_kind: MemoryRecordKind,
    pub source_id: String,
    pub session_id: String,
    pub session_title: String,
    pub project_path: Option<String>,
    #[serde(alias = "questionId", alias = "question_id")]
    pub turn_id: String,
    #[serde(alias = "questionIndex", alias = "question_index")]
    pub turn_index: i64,
    pub part_id: Option<String>,
    pub block_id: String,
    pub card_type: String,
    pub snippet: String,
    pub lexical_score: u64,
    pub semantic_score: u64,
    pub score: u64,
    pub sources: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MemoryRecallSearchResult {
    pub query: String,
    pub backend: String,
    pub total_count: usize,
    pub hits: Vec<MemoryRecallSearchHit>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MemoryRecallSessionStatus {
    Active,
    Completed,
    Failed,
    Cancelled,
    ResumeUnavailable,
}

impl MemoryRecallSessionStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::ResumeUnavailable => "resume_unavailable",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MemoryRecallTurnStatus {
    Queued,
    Running,
    Completed,
    Failed,
    Cancelled,
    ResumeUnavailable,
}

impl MemoryRecallTurnStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::ResumeUnavailable => "resume_unavailable",
        }
    }

    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Completed | Self::Failed | Self::Cancelled | Self::ResumeUnavailable
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", from = "MemoryRecallSessionReferenceWire")]
pub struct MemoryRecallSessionReference {
    pub record_kind: MemoryRecordKind,
    pub session_id: String,
    pub turn_id: Option<String>,
}

/// 将历史 Recall 中的 `conversation-question-*` / `web-record-question-*`
/// 归一化为当前 `*-turn-*` 主键前缀；其它值（如自定义测试 ID）原样返回。
pub fn normalize_legacy_recall_turn_id(id: &str) -> String {
    let trimmed = id.trim();
    if let Some(rest) = trimmed.strip_prefix("conversation-question-") {
        format!("conversation-turn-{rest}")
    } else if let Some(rest) = trimmed.strip_prefix("web-record-question-") {
        format!("web-record-turn-{rest}")
    } else {
        trimmed.to_string()
    }
}

/// 将历史 Recall 的 Prompt 块 ID（`{turn_id}-question` 及旧 `-question-` 前缀）
/// 归一化为 `{normalized_turn_id}-prompt`；非 Prompt 块 ID（如 `turn-1-answer`、`conversation-part-*`）保持原样。
pub fn normalize_legacy_recall_block_id(block_id: &str) -> String {
    let trimmed = block_id.trim();
    if let Some(prefix) = trimmed
        .strip_suffix("-question")
        .or_else(|| trimmed.strip_suffix("-prompt"))
    {
        format!("{}-prompt", normalize_legacy_recall_turn_id(prefix))
    } else {
        trimmed.to_string()
    }
}

fn non_empty_trimmed(value: Option<String>) -> Option<String> {
    value.and_then(|raw| {
        let trimmed = raw.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_string())
    })
}

/// 历史 Recall 输出把轮次引用写成 `questionId` / `question_id`，
/// 且可能同时保留 `turnId: null`；这里显式合并两个来源，避免重复字段直接反序列化失败。
#[derive(Deserialize, JsonSchema)]
struct MemoryRecallSessionReferenceWire {
    #[serde(rename = "recordKind", alias = "record_kind")]
    record_kind: MemoryRecordKind,
    #[serde(rename = "sessionId", alias = "session_id")]
    session_id: String,
    #[serde(default, rename = "turnId", alias = "turn_id")]
    turn_id: Option<String>,
    #[serde(default, rename = "questionId", alias = "question_id")]
    #[schemars(skip)]
    legacy_turn_id: Option<String>,
}

impl From<MemoryRecallSessionReferenceWire> for MemoryRecallSessionReference {
    fn from(wire: MemoryRecallSessionReferenceWire) -> Self {
        Self {
            record_kind: wire.record_kind,
            session_id: wire.session_id,
            turn_id: non_empty_trimmed(wire.turn_id)
                .or_else(|| non_empty_trimmed(wire.legacy_turn_id))
                .map(|id| normalize_legacy_recall_turn_id(&id)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(
    rename_all = "camelCase",
    try_from = "MemoryRecallContentReferenceWire"
)]
pub struct MemoryRecallContentReference {
    pub record_kind: MemoryRecordKind,
    pub session_id: String,
    pub turn_id: String,
    pub part_id: Option<String>,
    pub block_id: String,
}

#[derive(Deserialize, JsonSchema)]
struct MemoryRecallContentReferenceWire {
    #[serde(rename = "recordKind", alias = "record_kind")]
    record_kind: MemoryRecordKind,
    #[serde(rename = "sessionId", alias = "session_id")]
    session_id: String,
    #[serde(default, rename = "turnId", alias = "turn_id")]
    turn_id: Option<String>,
    #[serde(default, rename = "questionId", alias = "question_id")]
    #[schemars(skip)]
    legacy_turn_id: Option<String>,
    #[serde(default, rename = "partId", alias = "part_id")]
    part_id: Option<String>,
    #[serde(rename = "blockId", alias = "block_id")]
    block_id: String,
}

impl TryFrom<MemoryRecallContentReferenceWire> for MemoryRecallContentReference {
    type Error = String;

    fn try_from(wire: MemoryRecallContentReferenceWire) -> Result<Self, Self::Error> {
        let turn_id = non_empty_trimmed(wire.turn_id)
            .or_else(|| non_empty_trimmed(wire.legacy_turn_id))
            .ok_or_else(|| "missing field `turnId`".to_string())?;
        Ok(Self {
            record_kind: wire.record_kind,
            session_id: wire.session_id,
            turn_id: normalize_legacy_recall_turn_id(&turn_id),
            part_id: wire.part_id,
            block_id: normalize_legacy_recall_block_id(&wire.block_id),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MemoryRecallStructuredOutput {
    pub answer: String,
    #[serde(alias = "session_references")]
    pub session_references: Vec<MemoryRecallSessionReference>,
    #[serde(alias = "content_references")]
    pub content_references: Vec<MemoryRecallContentReference>,
    #[serde(alias = "follow_up_suggestions")]
    pub follow_up_suggestions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MemoryRecallTurn {
    pub id: String,
    pub session_id: String,
    pub sequence: i64,
    pub conversation_session_id: String,
    pub conversation_turn_id: String,
    pub status: MemoryRecallTurnStatus,
    pub user_text: String,
    pub structured_output: Option<MemoryRecallStructuredOutput>,
    pub last_error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MemoryRecallSession {
    pub id: String,
    pub status: MemoryRecallSessionStatus,
    pub scope: MemoryScope,
    pub execution_context_key: String,
    pub agent_id: String,
    pub model: Option<String>,
    pub turn_count: i64,
    pub active_turn_id: Option<String>,
    pub last_error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub turns: Vec<MemoryRecallTurn>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "camelCase")]
pub struct MemoryScope {
    pub app_id: Option<String>,
    pub source_id: Option<String>,
    pub project_path: Option<String>,
    pub session_id: Option<String>,
}

impl MemoryScope {
    pub fn fingerprint(&self) -> Result<String, String> {
        let payload = serde_json::to_vec(self).map_err(|error| error.to_string())?;
        Ok(format!("{:x}", Sha256::digest(payload)))
    }
}

pub const DEFAULT_MEMORY_CONTRACT_VERSION: &str = "memory.contract.v2";
pub const DEFAULT_BUDGET_POLICY_VERSION: &str = "budget.v1";
pub const DEFAULT_PROJECTION_POLICY_VERSION: &str = "projection.v2";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct BoundedMemoryBudgetPolicy {
    pub initial_pack_max_chars: usize,
    pub initial_pack_node_limit: usize,
    pub single_item_max_chars: usize,
    pub tool_response_max_chars: usize,
    pub tool_cumulative_max_chars: usize,
    pub tool_call_limit: usize,
    pub agent_output_max_chars: usize,
}

impl Default for BoundedMemoryBudgetPolicy {
    fn default() -> Self {
        Self {
            initial_pack_max_chars: 32_000,
            initial_pack_node_limit: 32,
            single_item_max_chars: 2_000,
            tool_response_max_chars: 4_000,
            tool_cumulative_max_chars: 20_000,
            tool_call_limit: 10,
            agent_output_max_chars: 8_000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MemoryRecipe {
    pub id: String,
    pub revision: i64,
    pub name: String,
    pub focus_areas: Vec<String>,
    pub ignored_topics: Vec<String>,
    pub terminology: Vec<String>,
    pub custom_instructions: Option<String>,
}

impl MemoryRecipe {
    pub fn default_builtin() -> Self {
        Self {
            id: "default".to_string(),
            revision: 1,
            name: "Default Balanced Recipe".to_string(),
            focus_areas: vec![
                "User goals, requirements and decisions".to_string(),
                "Architecture decisions and trade-offs".to_string(),
                "Verification outcomes, bugs and regressions".to_string(),
            ],
            ignored_topics: vec![
                "Transient debugging steps and compiler spam".to_string(),
                "Sensitive credentials and tokens".to_string(),
            ],
            terminology: vec![],
            custom_instructions: None,
        }
    }

    pub fn content_hash(&self) -> String {
        let payload = serde_json::to_vec(self).unwrap_or_default();
        format!("{:x}", Sha256::digest(payload))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MemoryRecipeSnapshot {
    pub recipe_id: String,
    pub revision: i64,
    pub content_hash: String,
    pub focus_areas: Vec<String>,
    pub ignored_topics: Vec<String>,
    pub terminology: Vec<String>,
    pub custom_instructions: Option<String>,
}

impl From<&MemoryRecipe> for MemoryRecipeSnapshot {
    fn from(recipe: &MemoryRecipe) -> Self {
        Self {
            recipe_id: recipe.id.clone(),
            revision: recipe.revision,
            content_hash: recipe.content_hash(),
            focus_areas: recipe.focus_areas.clone(),
            ignored_topics: recipe.ignored_topics.clone(),
            terminology: recipe.terminology.clone(),
            custom_instructions: recipe.custom_instructions.clone(),
        }
    }
}

impl MemoryRecipeSnapshot {
    pub fn to_recipe(&self) -> MemoryRecipe {
        MemoryRecipe {
            id: self.recipe_id.clone(),
            revision: self.revision,
            name: "Bound Recipe".to_string(),
            focus_areas: self.focus_areas.clone(),
            ignored_topics: self.ignored_topics.clone(),
            terminology: self.terminology.clone(),
            custom_instructions: self.custom_instructions.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MemoryExecutionWorkOrder {
    pub work_order_id: String,
    pub session_id: String,
    pub source_id: String,
    pub source_revision: i64,
    pub source_fingerprint: String,
    pub contract_version: String,
    pub budget_policy_version: String,
    pub budget_policy: BoundedMemoryBudgetPolicy,
    pub recipe: MemoryRecipeSnapshot,
    pub input_fingerprint: String,
    pub created_at: String,
}

impl MemoryExecutionWorkOrder {
    pub fn compute_input_fingerprint(
        source_fingerprint: &str,
        recipe_hash: &str,
        contract_version: &str,
        budget_version: &str,
    ) -> String {
        let combined = format!(
            "{}:{}:{}:{}",
            source_fingerprint, recipe_hash, contract_version, budget_version
        );
        format!("{:x}", Sha256::digest(combined.as_bytes()))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        work_order_id: String,
        session_id: String,
        source_id: String,
        source_revision: i64,
        source_fingerprint: String,
        recipe: &MemoryRecipe,
        budget_policy: BoundedMemoryBudgetPolicy,
        created_at: String,
    ) -> Self {
        let recipe_snapshot = MemoryRecipeSnapshot::from(recipe);
        let input_fingerprint = Self::compute_input_fingerprint(
            &source_fingerprint,
            &recipe_snapshot.content_hash,
            DEFAULT_MEMORY_CONTRACT_VERSION,
            DEFAULT_BUDGET_POLICY_VERSION,
        );
        Self {
            work_order_id,
            session_id,
            source_id,
            source_revision,
            source_fingerprint,
            contract_version: DEFAULT_MEMORY_CONTRACT_VERSION.to_string(),
            budget_policy_version: DEFAULT_BUDGET_POLICY_VERSION.to_string(),
            budget_policy,
            recipe: recipe_snapshot,
            input_fingerprint,
            created_at,
        }
    }

    pub fn is_allowed_tool(&self, tool_name: &str) -> bool {
        const ALLOWED_TOOLS: &[&str] = &[
            "get_session_outline",
            "search_session_content",
            "read_question_content",
            "read_content_node",
        ];
        ALLOWED_TOOLS.contains(&tool_name)
    }
}

#[cfg(test)]
#[path = "memory_tests.rs"]
mod tests;
