//! 会话全文搜索窄端口契约与纯 DTO（ADR-0029 / #520）。
//!
//! 保持 `asset_core::contracts` 纯净：零引用 `crate::tasks`，不引入任何检索引擎依赖。
//! `conversations` 仅依赖本端口 trait 与纯值对象；`conversation_search` 独占
//! `tantivy` / `tantivy-jieba` 并实现本端口。

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use super::error::{AppError, AppResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SearchRetrievalMode {
    Lexical,
    Semantic,
    Hybrid,
}

/// Stable identity and ranking facts for hits in a conversation search index.
///
/// The search engine owns index implementation while this value crosses back
/// into `conversations` so persisted content can be hydrated without
/// `conversations` depending on Tantivy.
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

#[derive(Debug, Clone)]
pub struct ConversationSessionSearchRequest {
    pub query: String,
    pub record_kind: String,
    pub adapter_id: Option<String>,
    pub source_id: Option<String>,
    pub project_path: Option<String>,
    pub aggregate_to_parent: bool,
}

#[derive(Debug, Clone)]
pub struct ConversationCardSearchRequest {
    pub query: String,
    pub record_kind: String,
    pub card_kinds: Vec<String>,
    pub semantic_roles: Vec<String>,
    pub include_prompts: bool,
    pub include_cards: bool,
    pub include_answers: bool,
    pub adapter_id: Option<String>,
    pub source_id: Option<String>,
    pub project_path: Option<String>,
    pub limit: usize,
    pub offset: usize,
}

#[async_trait::async_trait]
pub trait ConversationSearchPort: Send + Sync {
    async fn rebuild_index(
        &self,
        cancellation: Option<&CancellationToken>,
    ) -> AppResult<ConversationSearchIndexRebuildReport>;

    async fn advance_index(
        &self,
        session_ids: &[String],
        consumer_offset: Option<(&str, i64)>,
    ) -> AppResult<()>;

    async fn get_index_status(&self) -> AppResult<ConversationSearchIndexStatus>;

    async fn ensure_index_current(&self) -> AppResult<bool>;

    async fn search_session_ids(
        &self,
        request: ConversationSessionSearchRequest,
    ) -> AppResult<Option<Vec<String>>>;

    async fn search_cards(
        &self,
        request: ConversationCardSearchRequest,
    ) -> AppResult<Option<ConversationSearchMatches>>;
}

/// Fallback port when no derived search index is wired (e.g. isolated slice tests).
#[derive(Debug, Clone, Copy, Default)]
pub struct NoopConversationSearchPort;

#[async_trait::async_trait]
impl ConversationSearchPort for NoopConversationSearchPort {
    async fn rebuild_index(
        &self,
        cancellation: Option<&CancellationToken>,
    ) -> AppResult<ConversationSearchIndexRebuildReport> {
        if cancellation.is_some_and(CancellationToken::is_cancelled) {
            return Err(AppError::Cancelled(
                "conversation search index rebuild cancelled".to_string(),
            ));
        }
        Ok(ConversationSearchIndexRebuildReport {
            generation: String::new(),
            indexed_revision: 0,
            document_count: 0,
            size_bytes: 0,
            duration_ms: 0,
        })
    }

    async fn advance_index(
        &self,
        _session_ids: &[String],
        _consumer_offset: Option<(&str, i64)>,
    ) -> AppResult<()> {
        Ok(())
    }

    async fn get_index_status(&self) -> AppResult<ConversationSearchIndexStatus> {
        Ok(ConversationSearchIndexStatus {
            health: "disabled".to_string(),
            schema_version: 0,
            tokenizer_version: String::new(),
            source_revision: 0,
            indexed_revision: None,
            active_generation: None,
            document_count: 0,
            size_bytes: 0,
            active_size_bytes: 0,
            total_disk_bytes: 0,
            orphan_generation_count: 0,
            last_built_at: None,
            last_error: None,
            lease_owner: None,
            lease_expires_at: None,
            is_rebuilding: false,
            updated_at: String::new(),
            supported_modes: vec![SearchRetrievalMode::Lexical],
        })
    }

    async fn ensure_index_current(&self) -> AppResult<bool> {
        Ok(false)
    }

    async fn search_session_ids(
        &self,
        _request: ConversationSessionSearchRequest,
    ) -> AppResult<Option<Vec<String>>> {
        Ok(None)
    }

    async fn search_cards(
        &self,
        _request: ConversationCardSearchRequest,
    ) -> AppResult<Option<ConversationSearchMatches>> {
        Ok(None)
    }
}
