use std::collections::BTreeMap;

/// Stable identity and ranking facts for hits in a conversation search index.
///
/// Infrastructure owns the index implementation, while this value crosses
/// into Store so persisted conversation content can be hydrated without Store
/// depending on the search engine module.
#[derive(Debug, Clone)]
pub struct ConversationSearchMatch {
    pub document_id: String,
    pub session_id: String,
    pub card_type: String,
    pub score: usize,
    pub turn_id: String,
    pub part_id: String,
}

#[derive(Debug, Clone)]
pub struct ConversationSearchMatches {
    pub total_count: usize,
    pub hits: Vec<ConversationSearchMatch>,
    pub content_type_counts: BTreeMap<String, usize>,
    pub semantic_role_counts: BTreeMap<String, usize>,
}

/// 固定骨架：轮次最终回答的语义角色。
pub const ANSWER_SEMANTIC_ROLE: &str = "answer";

/// 归一化语义键：去除首尾空白、转小写，并将 `_` 统一成 `-`（兼容历史 `file_change` 等写法）。
pub fn normalize_conversation_semantic_key(value: &str) -> String {
    value.trim().to_ascii_lowercase().replace('_', "-")
}

/// 提取卡片标识去除适配器命名空间前缀后的尾段。
pub fn conversation_card_kind_leaf(kind: &str) -> &str {
    kind.rsplit('.').next().unwrap_or(kind).trim()
}

/// 卡片名是否属于轮次最终回答骨架（`answer` 或 `<adapter>.answer`）。
pub fn is_answer_card_kind(kind: &str) -> bool {
    conversation_card_kind_leaf(kind).eq_ignore_ascii_case(ANSWER_SEMANTIC_ROLE)
}

/// 语义角色是否表示轮次最终回答（容忍大小写与 `_`/`-` 拼写差异）。
pub fn is_answer_semantic_role(role: &str) -> bool {
    normalize_conversation_semantic_key(role) == ANSWER_SEMANTIC_ROLE
}
