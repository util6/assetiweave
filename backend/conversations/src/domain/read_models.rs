use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::projection::{ConversationCardRenderer, ConversationContentNode};
use super::{
    ConversationAdapter, ConversationPart, ConversationPartRole, ConversationSession,
    ConversationTurn,
};
use crate::pricing::model_tags::{ModelTagDefinitionDto, SessionModelTagSummaryDto};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConversationRecordKind {
    Session,
    Web,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize, JsonSchema)]
#[serde(transparent)]
pub struct ConversationSearchCardType(String);

impl ConversationSearchCardType {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn prompt() -> Self {
        Self::new("prompt")
    }

    #[cfg(test)]
    pub fn answer() -> Self {
        Self::new("answer")
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(transparent)]
pub struct ConversationExportContentFilter(BTreeMap<String, bool>);

impl ConversationExportContentFilter {
    pub fn is_visible(&self, kind: &str) -> bool {
        self.0.get(kind).copied().unwrap_or(true)
    }

    fn lookup_visibility(&self, target: &str) -> Option<bool> {
        if let Some(visible) = self.0.get(target) {
            return Some(*visible);
        }
        let normalized_target = crate::search::types::normalize_conversation_semantic_key(target);
        if normalized_target.is_empty() {
            return None;
        }
        self.0.iter().find_map(|(key, visible)| {
            (crate::search::types::normalize_conversation_semantic_key(key) == normalized_target)
                .then_some(*visible)
        })
    }

    /// 内容节点可见性。
    ///
    /// 求值顺序固定为「原始 `node_type` 精确键 → 归一化 `node_type` 键 →
    /// 归一化聚合键（`semantic_role` 优先，缺省回退去前缀尾段；小写、`_`→`-`）→ 默认可见」，
    /// 与前端 `conversationCardGroupKeyFor` 保持同一口径，并兼容带下划线的历史过滤键。
    pub fn is_visible_node(&self, kind: &str, semantic_role: Option<&str>) -> bool {
        if let Some(visible) = self.0.get(kind) {
            return *visible;
        }
        if let Some(visible) = self.lookup_visibility(kind) {
            return visible;
        }
        let aggregate_key = semantic_role
            .map(crate::search::types::normalize_conversation_semantic_key)
            .filter(|role| !role.is_empty())
            .unwrap_or_else(|| {
                crate::search::types::normalize_conversation_semantic_key(
                    crate::search::types::conversation_card_kind_leaf(kind),
                )
            });
        if !aggregate_key.is_empty() {
            if let Some(visible) = self.lookup_visibility(&aggregate_key) {
                return visible;
            }
        }
        true
    }
}

impl Default for ConversationExportContentFilter {
    /// 缺省是空映射：未显式置 `false` 的内容节点一律可见。
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConversationExportFormat {
    #[default]
    Rendered,
    Raw,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversationSessionListItem {
    #[serde(flatten)]
    pub session: ConversationSession,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub short_id: String,
    pub turn_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_turn_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_start_turn_index: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_start_prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_end_turn_index: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_end_prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub model_tags: Vec<SessionModelTagSummaryDto>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConversationTurnDetail {
    pub turn: ConversationTurn,
    pub parts: Vec<ConversationPart>,
    pub projected_content_nodes: Vec<ConversationContentNode>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConversationBlockLocator {
    pub record_kind: String,
    pub session_id: String,
    pub turn_id: String,
    pub block_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part_id: Option<String>,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub semantic_role: Option<String>,
    pub renderer: ConversationCardRenderer,
    pub role: ConversationPartRole,
    pub content_length: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConversationBlockDetail {
    #[serde(flatten)]
    pub locator: ConversationBlockLocator,
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub translated_content: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConversationSessionDetail {
    pub session: ConversationSession,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub short_id: String,
    pub turns: Vec<ConversationTurnDetail>,
    /// 本会话内去重后的「原始模型名 → 命中的标签定义」字典，避免逐轮重复嵌入。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub resolved_model_tags: BTreeMap<String, Vec<ModelTagDefinitionDto>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[allow(dead_code)]
pub struct ConversationSessionOutline {
    pub session_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub turns: Vec<ConversationTurnOutline>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct ConversationTurnOutline {
    pub turn_id: String,
    pub turn_index: usize,
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub cards: Vec<ConversationCardRunGroup>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct ConversationCardRunGroup {
    pub card_kind: String,
    pub count: usize,
    pub card_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_label: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub command_labels: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SearchRetrievalMode {
    Lexical,
    Semantic,
    Hybrid,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ConversationSearchIndexStatus {
    pub health: String,
    pub schema_version: i64,
    pub tokenizer_version: String,
    pub source_revision: i64,
    pub indexed_revision: Option<i64>,
    pub active_generation: Option<String>,
    pub document_count: i64,
    /// 活跃代目录的体积。保留为兼容别名，语义与 [`Self::active_size_bytes`] 相同。
    pub size_bytes: i64,
    /// 当前活跃代目录内全部文件字节数。
    pub active_size_bytes: i64,
    /// 该租户索引根目录（含所有代际与 `.tmp`）的全部文件字节数。
    pub total_disk_bytes: i64,
    /// 根目录下既非活跃代、也非保留上一代的 `generation-*` 目录数（含 `.tmp`）。
    pub orphan_generation_count: i64,
    pub last_built_at: Option<String>,
    pub last_error: Option<String>,
    pub lease_owner: Option<String>,
    pub lease_expires_at: Option<String>,
    pub is_rebuilding: bool,
    pub updated_at: String,
    pub supported_modes: Vec<SearchRetrievalMode>,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ConversationSearchIndexRebuildReport {
    pub generation: String,
    pub indexed_revision: i64,
    pub document_count: i64,
    pub size_bytes: i64,
    pub duration_ms: u64,
}

/// 会话同步模式。
///
/// 热路径（`Incremental`）只在"没有成功版本凭据或版本令牌变化"时重扫会话，
/// 完全不枚举全盘做缺失对账；冷路径（`Full`）额外承担 missing / resurrect 对账。
/// 该枚举由应用编排层决定，并原样传到仓储导入边界，避免仓储自行猜测调用意图。
#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ConversationSyncMode {
    #[default]
    Incremental,
    Full,
}

impl ConversationSyncMode {
    /// 是否使用已落库版本做增量差集。
    pub fn uses_known_versions(self) -> bool {
        matches!(self, Self::Incremental)
    }

    /// 是否执行缺失 / 复活对账这类冷路径工作。
    pub fn reconciles_missing_sessions(self) -> bool {
        matches!(self, Self::Full)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ConversationSearchHit {
    pub session: ConversationSessionListItem,
    pub turn_id: String,
    pub turn_index: usize,
    pub prompt_title: String,
    pub part_id: Option<String>,
    pub block_id: String,
    pub card_type: ConversationSearchCardType,
    pub snippet: String,
    pub score: usize,
    /// 命中发生在 `Subagent Session` 内部时，附带其父会话 ID，供调用方给出返回面包屑。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_session_id: Option<String>,
    /// 命中发生在 `Subagent Session` 内部时，附带父会话里派发它的轮次序号。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_turn_index: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub incremental: Option<ConversationSearchIncrementalMatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub highlight_segments: Option<Vec<ConversationSearchHighlightSegment>>,
    /// 命中为系统触发轮 Prompt 时回填 `"system"`，其余命中保持缺省。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_kind: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConversationSearchIncrementalMatch {
    pub sync_run_id: String,
    pub change_kind: String,
    pub observed_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConversationSearchHighlightSegment {
    pub text: String,
    pub matched: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConversationSearchPage {
    pub total_count: usize,
    pub hits: Vec<ConversationSearchHit>,
}

/// Immutable domain catalog published through the shared kernel snapshot.
/// Package manifests remain domain-owned; this catalog only provides the
/// complete adapter registration view consumed by conversation workflows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[allow(dead_code)]
pub struct ConversationAdapterCatalog {
    pub adapters: Vec<ConversationAdapter>,
}

impl ConversationAdapterCatalog {
    #[allow(dead_code)]
    pub fn new(adapters: Vec<ConversationAdapter>) -> Self {
        Self { adapters }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ConversationSearchScope {
    pub record_kind: String,
    pub adapter_id: Option<String>,
    pub source_id: Option<String>,
    pub project_path: Option<String>,
    pub query: String,
    pub content_types: Vec<ConversationSearchCardType>,
    pub card_kinds: Vec<String>,
    pub semantic_roles: Vec<String>,
    pub include_prompts: bool,
    pub include_cards: bool,
    pub include_answers: bool,
    pub since: Option<String>,
    pub until: Option<String>,
    pub timeline: bool,
    pub limit: usize,
    pub offset: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConversationSearchResult {
    pub query: String,
    pub record_kind: String,
    pub scope: ConversationSearchScope,
    pub total_count: usize,
    pub hits: Vec<ConversationSearchHit>,
    pub backend: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub incremental: Option<ConversationSearchIncrementalScope>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_type_counts: Option<BTreeMap<String, usize>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub semantic_role_counts: Option<BTreeMap<String, usize>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConversationSearchIncrementalScope {
    pub recent_runs: usize,
    pub included_run_count: usize,
    pub changed_session_count: usize,
}

#[cfg(test)]
#[path = "read_models_tests.rs"]
mod tests;
