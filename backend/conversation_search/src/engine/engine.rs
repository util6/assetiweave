use super::collectors::{CardFacetCollector, SessionIdCollector};
use super::query_builder::*;
use super::schema::{
    build_conversation_schema, register_conversation_tokenizers, truncate_title_for_ngram,
    ConversationSearchSchema,
};
use asset_core::contracts::conversation_search_port::{
    ConversationSearchMatch, ConversationSearchMatches,
};
use asset_core::contracts::id_fragment::conversation_id_fragment;
use asset_core::contracts::{InfraError, InfraResult};
use conversations::conversation_id_search_term;
use std::collections::BTreeSet;
use std::path::Path;
use tantivy::{
    collector::{Count, TopDocs},
    doc,
    indexer::LogMergePolicy,
    schema::TantivyDocument,
    Index, IndexReader, IndexWriter, ReloadPolicy, Term,
};

pub(super) const INCREMENTAL_WRITER_HEAP_BYTES: usize = 15 * 1024 * 1024;
pub(super) const REBUILD_WRITER_HEAP_BYTES: usize = 40_000_000;
const INCREMENTAL_MERGE_SEGMENT_THRESHOLD: usize = 8;

pub struct ConversationSearchDocument {
    document_kind: String,
    document_id: String,
    record_kind: String,
    session_id: String,
    card_kind: String,
    semantic_role: String,
    prompt_title: String,
    /// Session 文档承载的会话标题；Prompt/Card 文档为空。
    session_title: String,
    /// 子代理会话的可见父会话 ID；根会话为空。
    parent_session_id: String,
    content: String,
    adapter_id: String,
    source_id: String,
    project_path: String,
    turn_id: String,
    part_id: String,
    id_fragments: BTreeSet<String>,
}

impl ConversationSearchDocument {
    #[allow(clippy::too_many_arguments)]
    pub fn scoped_document(
        document_kind: &str,
        record_kind: &str,
        session_id: &str,
        document_id: &str,
        card_kind: &str,
        semantic_role: &str,
        prompt_title: &str,
        content: &str,
        adapter_id: &str,
        source_id: &str,
        project_path: &str,
        turn_id: &str,
        part_id: &str,
    ) -> Self {
        let id_fragments = [session_id, turn_id, part_id, document_id]
            .into_iter()
            .map(conversation_id_fragment)
            .filter(|fragment| conversation_id_search_term(fragment).is_some())
            .collect();
        Self {
            document_kind: document_kind.to_string(),
            document_id: document_id.to_string(),
            record_kind: record_kind.to_string(),
            session_id: session_id.to_string(),
            card_kind: card_kind.to_string(),
            semantic_role: semantic_role.to_string(),
            prompt_title: prompt_title.to_string(),
            session_title: String::new(),
            parent_session_id: String::new(),
            content: content.to_string(),
            adapter_id: adapter_id.to_string(),
            source_id: source_id.to_string(),
            project_path: project_path.to_string(),
            turn_id: turn_id.to_string(),
            part_id: part_id.to_string(),
            id_fragments,
        }
    }

    /// 补上会话级作用域。Session 文档必须携带，Prompt/Card 也携带以便按父会话归集。
    pub fn with_session_scope(
        mut self,
        session_title: &str,
        parent_session_id: Option<&str>,
    ) -> Self {
        self.session_title = session_title.to_string();
        self.parent_session_id = parent_session_id.unwrap_or_default().to_string();
        self
    }

    #[allow(dead_code)]
    pub fn session_id(&self) -> &str {
        &self.session_id
    }
}

#[derive(Clone)]
pub struct ConversationCardQuery {
    pub query: String,
    pub record_kind: String,
    pub card_kinds: Vec<String>,
    pub semantic_roles: Vec<String>,
    pub include_prompts: bool,
    pub include_cards: bool,
    /// 是否检索轮次最终回答（固定骨架的另一半）；缺省包含，`false` 时无条件排除。
    pub include_answers: bool,
    pub limit: usize,
    pub offset: usize,
    pub adapter_id: Option<String>,
    pub source_id: Option<String>,
    pub project_path: Option<String>,
}

/// Session 列表检索的查询：只返回会话身份，展示字段由 SQLite 事实水合。
#[derive(Clone)]
pub struct ConversationSessionQuery {
    pub query: String,
    pub record_kind: String,
    pub adapter_id: Option<String>,
    pub source_id: Option<String>,
    pub project_path: Option<String>,
    /// 是否把子代理会话的命中归集到它的可见父会话。
    ///
    /// 默认列表需要归集；列出某父会话名下的子会话时不需要。
    pub aggregate_to_parent: bool,
}

#[cfg(test)]
pub(super) struct InMemoryConversationIndex {
    index: Index,
    fields: ConversationSearchSchema,
}

#[cfg(test)]
impl InMemoryConversationIndex {
    pub(super) fn new() -> InfraResult<Self> {
        let fields = build_conversation_schema();
        let index = Index::create_in_ram(fields.schema.clone());
        register_conversation_tokenizers(&index);
        Ok(Self { index, fields })
    }

    #[cfg(test)]
    pub(super) fn replace_documents(
        &self,
        documents: &[ConversationSearchDocument],
    ) -> InfraResult<()> {
        replace_documents_with_checkpoint(&self.index, &self.fields, documents, &mut || Ok(()))
    }

    pub(super) fn search_cards(
        &self,
        request: &ConversationCardQuery,
    ) -> InfraResult<ConversationSearchMatches> {
        let reader = self
            .index
            .reader_builder()
            .reload_policy(ReloadPolicy::Manual)
            .try_into()
            .map_err(InfraError::external)?;
        search_cards_with_reader(&self.index, &reader, &self.fields, request)
    }

    pub(super) fn search_session_ids(
        &self,
        request: &ConversationSessionQuery,
    ) -> InfraResult<Vec<String>> {
        let reader = self
            .index
            .reader_builder()
            .reload_policy(ReloadPolicy::Manual)
            .try_into()
            .map_err(InfraError::external)?;
        search_session_ids_with_reader(&self.index, &reader, &self.fields, request)
    }
}

pub(super) struct DiskConversationIndex {
    pub(super) index: Index,
    pub(super) fields: ConversationSearchSchema,
    pub(super) reader: IndexReader,
}

impl DiskConversationIndex {
    pub(super) fn create(path: &Path) -> InfraResult<Self> {
        std::fs::create_dir_all(path).map_err(InfraError::external)?;
        let fields = build_conversation_schema();
        let index =
            Index::create_in_dir(path, fields.schema.clone()).map_err(InfraError::external)?;
        register_conversation_tokenizers(&index);
        let reader = index
            .reader_builder()
            .reload_policy(ReloadPolicy::Manual)
            .try_into()
            .map_err(InfraError::external)?;
        Ok(Self {
            index,
            fields,
            reader,
        })
    }

    pub(super) fn open(path: &Path) -> InfraResult<Self> {
        let fields = build_conversation_schema();
        let index = Index::open_in_dir(path).map_err(InfraError::external)?;
        register_conversation_tokenizers(&index);
        let reader = index
            .reader_builder()
            .reload_policy(ReloadPolicy::Manual)
            .try_into()
            .map_err(InfraError::external)?;
        Ok(Self {
            index,
            fields,
            reader,
        })
    }

    pub(super) fn create_writer(&self, heap_bytes: usize) -> InfraResult<IndexWriter> {
        let writer = self
            .index
            .writer(heap_bytes)
            .map_err(InfraError::external)?;
        let mut policy = LogMergePolicy::default();
        policy.set_min_num_segments(4);
        writer.set_merge_policy(Box::new(policy));
        Ok(writer)
    }

    pub(super) fn reload_reader(&self) -> InfraResult<()> {
        self.reader.reload().map_err(InfraError::external)
    }

    /// 在当前代索引上按会话替换文档，返回提交后的存活文档数。
    pub(super) fn apply_session_documents(
        &self,
        session_ids: &[String],
        documents: &[ConversationSearchDocument],
    ) -> InfraResult<i64> {
        apply_session_documents(self, session_ids, documents)?;
        self.reload_reader()?;
        Ok(i64::try_from(self.reader.searcher().num_docs()).unwrap_or(i64::MAX))
    }

    pub(super) fn search_cards(
        &self,
        request: &ConversationCardQuery,
    ) -> InfraResult<ConversationSearchMatches> {
        self.reload_reader()?;
        search_cards_with_reader(&self.index, &self.reader, &self.fields, request)
    }

    pub(super) fn search_session_ids(
        &self,
        request: &ConversationSessionQuery,
    ) -> InfraResult<Vec<String>> {
        self.reload_reader()?;
        search_session_ids_with_reader(&self.index, &self.reader, &self.fields, request)
    }
}

#[cfg(test)]
fn replace_documents_with_checkpoint<F>(
    index: &Index,
    fields: &ConversationSearchSchema,
    documents: &[ConversationSearchDocument],
    checkpoint: &mut F,
) -> InfraResult<()>
where
    F: FnMut() -> InfraResult<()>,
{
    let mut writer = index
        .writer(REBUILD_WRITER_HEAP_BYTES)
        .map_err(InfraError::external)?;
    let mut policy = LogMergePolicy::default();
    policy.set_min_num_segments(4);
    writer.set_merge_policy(Box::new(policy));
    checkpoint()?;
    writer
        .delete_all_documents()
        .map_err(InfraError::external)?;
    for item in documents {
        checkpoint()?;
        writer
            .add_document(build_document(fields, item))
            .map_err(InfraError::external)?;
    }
    checkpoint()?;
    writer.commit().map_err(InfraError::external)?;
    let _ = writer.wait_merging_threads();
    Ok(())
}

pub(super) fn build_document(
    fields: &ConversationSearchSchema,
    item: &ConversationSearchDocument,
) -> TantivyDocument {
    let session_title_ngram = truncate_title_for_ngram(&item.session_title);
    let prompt_title_ngram = truncate_title_for_ngram(&item.prompt_title);
    let mut document = doc!(
            fields.document_kind => item.document_kind.as_str(),
            fields.document_id => item.document_id.as_str(),
            fields.record_kind => item.record_kind.as_str(),
            fields.session_id => item.session_id.as_str(),
            fields.parent_session_id => item.parent_session_id.as_str(),
            fields.turn_id => item.turn_id.as_str(),
            fields.part_id => item.part_id.as_str(),
            fields.card_kind => item.card_kind.as_str(),
            fields.semantic_role => item.semantic_role.as_str(),
            fields.adapter_id => item.adapter_id.as_str(),
            fields.source_id => item.source_id.as_str(),
            fields.project_path => item.project_path.as_str(),
            fields.session_title_zh => item.session_title.as_str(),
            fields.session_title_ngram => session_title_ngram,
            fields.prompt_title_zh => item.prompt_title.as_str(),
            fields.prompt_title_ngram => prompt_title_ngram,
            fields.content_zh => item.content.as_str(),
    );
    for fragment in &item.id_fragments {
        document.add_text(fields.id_fragment, fragment);
    }
    document
}

/// 按会话替换索引文档：使用 15 MiB 堆预算执行删旧 + 写新 + 提交；
/// 当可检索碎片段超过 8 个时收敛合并，避免碎片膨胀。
fn apply_session_documents(
    disk: &DiskConversationIndex,
    session_ids: &[String],
    documents: &[ConversationSearchDocument],
) -> InfraResult<()> {
    let mut writer = disk.create_writer(INCREMENTAL_WRITER_HEAP_BYTES)?;
    for session_id in session_ids {
        writer.delete_term(Term::from_field_text(disk.fields.session_id, session_id));
    }
    for item in documents {
        writer
            .add_document(build_document(&disk.fields, item))
            .map_err(InfraError::external)?;
    }
    writer.commit().map_err(InfraError::external)?;

    let mut metas = disk
        .index
        .searchable_segment_metas()
        .map_err(InfraError::external)?;
    if metas.len() > INCREMENTAL_MERGE_SEGMENT_THRESHOLD {
        metas.sort_by_key(|m| m.num_docs());
        let merge_ids: Vec<_> = metas
            .iter()
            .take(metas.len().saturating_sub(2))
            .map(|m| m.id())
            .collect();
        if merge_ids.len() >= 2 {
            if let Err(err) = writer.merge(&merge_ids).wait() {
                tracing::warn!(error = %err, "failed to merge incremental Tantivy segments");
            }
        }
        if let Err(err) = writer.wait_merging_threads() {
            tracing::warn!(error = %err, "failed to join Tantivy merging threads after incremental commit");
        }
    }
    Ok(())
}

fn search_session_ids_with_reader(
    index: &Index,
    reader: &IndexReader,
    fields: &ConversationSearchSchema,
    request: &ConversationSessionQuery,
) -> InfraResult<Vec<String>> {
    let query = request.query.trim();
    if query.is_empty() {
        return Err(InfraError::Validation(
            "conversation search query is required".to_string(),
        ));
    }
    if query.chars().count() > 512 {
        return Err(InfraError::Validation(
            "conversation search query must not exceed 512 characters".to_string(),
        ));
    }
    let query_clause = build_session_query(index, fields, query, request)?;
    let searcher = reader.searcher();
    if searcher.num_docs() == 0 {
        return Ok(Vec::new());
    }
    let session_ids = searcher
        .search(
            &query_clause,
            &SessionIdCollector {
                aggregate_to_parent: request.aggregate_to_parent,
            },
        )
        .map_err(InfraError::external)?;
    Ok(session_ids.into_iter().collect())
}

fn search_cards_with_reader(
    index: &Index,
    reader: &IndexReader,
    fields: &ConversationSearchSchema,
    request: &ConversationCardQuery,
) -> InfraResult<ConversationSearchMatches> {
    let query = request.query.trim();
    if query.is_empty() {
        return Err(InfraError::Validation(
            "conversation search query is required".to_string(),
        ));
    }
    if query.chars().count() > 512 {
        return Err(InfraError::Validation(
            "conversation search query must not exceed 512 characters".to_string(),
        ));
    }
    let query_clause = build_card_query(index, fields, query, request)?;
    let searcher = reader.searcher();
    if searcher.num_docs() == 0 {
        return Ok(ConversationSearchMatches {
            total_count: 0,
            hits: Vec::new(),
            content_type_counts: std::collections::BTreeMap::new(),
            semantic_role_counts: std::collections::BTreeMap::new(),
        });
    }
    let mut facet_request = request.clone();
    facet_request.card_kinds.clear();
    facet_request.semantic_roles.clear();
    facet_request.include_prompts = true;
    facet_request.include_cards = true;
    let facet_query = build_card_query(index, fields, query, &facet_request)?;
    let facets = searcher
        .search(&facet_query, &CardFacetCollector)
        .map_err(InfraError::external)?;

    let total_count = searcher
        .search(&query_clause, &Count)
        .map_err(InfraError::external)?;
    let top_docs = searcher
        .search(
            &query_clause,
            &TopDocs::with_limit(request.limit)
                .and_offset(request.offset)
                .order_by_score(),
        )
        .map_err(InfraError::external)?;
    let mut hits = Vec::with_capacity(top_docs.len());
    for (score, address) in top_docs {
        let document = searcher
            .doc::<TantivyDocument>(address)
            .map_err(InfraError::external)?;
        hits.push(ConversationSearchMatch {
            document_id: stored_text(&document, fields.document_id)?,
            session_id: stored_text(&document, fields.session_id)?,
            card_type: stored_text(&document, fields.card_kind)?,
            score: score_to_integer(score),
            turn_id: stored_text(&document, fields.turn_id)?,
            part_id: stored_text(&document, fields.part_id)?,
        });
    }
    Ok(ConversationSearchMatches {
        total_count,
        hits,
        content_type_counts: facets.content_type_counts,
        semantic_role_counts: facets.semantic_role_counts,
    })
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
