use super::*;
use crate::backend::infrastructure::search::conversation::schema::JIEBA_TOKENIZER;
use tantivy::query::AllQuery;
use tantivy::query::TermQuery;
use tantivy::schema::IndexRecordOption;

impl ConversationSearchDocument {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn scoped_card(
        record_kind: &str,
        session_id: &str,
        document_id: &str,
        card_kind: &str,
        prompt_title: &str,
        content: &str,
        adapter_id: &str,
        source_id: &str,
        project_path: &str,
        turn_id: &str,
        part_id: &str,
    ) -> Self {
        Self::scoped_document(
            "card",
            record_kind,
            session_id,
            document_id,
            card_kind,
            "",
            prompt_title,
            content,
            adapter_id,
            source_id,
            project_path,
            turn_id,
            part_id,
        )
    }
}

#[test]
fn in_memory_index_searches_cards_and_applies_scope_filters() {
    let index = InMemoryConversationIndex::new().expect("create conversation index");
    index
        .replace_documents(&[
            ConversationSearchDocument::scoped_document(
                "prompt",
                "session",
                "session-1",
                "turn-1-prompt",
                "prompt",
                "",
                "Tantivy 本地搜索",
                "如何实现中文全文搜索",
                "",
                "",
                "",
                "",
                "",
            ),
            ConversationSearchDocument::scoped_document(
                "card",
                "web",
                "session-2",
                "turn-2:answer",
                "answer",
                "answer",
                "Deploy pipeline",
                "Use a release pipeline with rollback support",
                "",
                "",
                "",
                "",
                "",
            ),
        ])
        .expect("index conversation cards");

    let reader = index.index.reader().expect("open diagnostic reader");
    let searcher = reader.searcher();
    assert_eq!(searcher.search(&AllQuery, &Count).expect("count cards"), 2);
    let card_filter = TermQuery::new(
        Term::from_field_text(index.fields.document_kind, "card"),
        IndexRecordOption::Basic,
    );
    assert_eq!(
        searcher
            .search(&card_filter, &Count)
            .expect("count card documents"),
        1
    );
    let chinese_term = TermQuery::new(
        Term::from_field_text(index.fields.content_zh, "全文"),
        IndexRecordOption::WithFreqsAndPositions,
    );
    assert_eq!(
        searcher
            .search(&chinese_term, &Count)
            .expect("count Chinese term"),
        1
    );
    assert!(tokens_for(&index.index, JIEBA_TOKENIZER, "全文搜索")
        .expect("tokenize Chinese query")
        .iter()
        .any(|token| token == "全文"));

    let chinese = index
        .search_cards(&ConversationCardQuery {
            query: "全文搜索".to_string(),
            record_kind: "session".to_string(),
            card_kinds: Vec::new(),
            semantic_roles: Vec::new(),
            include_prompts: true,
            include_cards: false,
            include_answers: false,
            limit: 20,
            offset: 0,
            adapter_id: None,
            source_id: None,
            project_path: None,
        })
        .expect("search Chinese card");
    assert_eq!(chinese.total_count, 1);
    assert_eq!(chinese.hits[0].document_id, "turn-1-prompt");
    assert_eq!(chinese.hits[0].session_id, "session-1");
    assert_eq!(chinese.hits[0].card_type, "prompt");
    assert_eq!(chinese.content_type_counts.get("prompt"), Some(&1));
    assert_eq!(chinese.content_type_counts.get("question"), None);
    assert_eq!(chinese.content_type_counts.get("answer"), None);

    let partial_title = index
        .search_cards(&ConversationCardQuery {
            query: "antiv".to_string(),
            record_kind: "session".to_string(),
            card_kinds: Vec::new(),
            semantic_roles: Vec::new(),
            include_prompts: true,
            include_cards: false,
            include_answers: false,
            limit: 20,
            offset: 0,
            adapter_id: None,
            source_id: None,
            project_path: None,
        })
        .expect("search partial metadata ngram");
    assert_eq!(partial_title.total_count, 1);

    let filtered = index
        .search_cards(&ConversationCardQuery {
            query: "pipeline".to_string(),
            record_kind: "web".to_string(),
            card_kinds: Vec::new(),
            semantic_roles: Vec::new(),
            include_prompts: true,
            include_cards: false,
            include_answers: false,
            limit: 20,
            offset: 0,
            adapter_id: None,
            source_id: None,
            project_path: None,
        })
        .expect("filter web cards");
    assert_eq!(filtered.total_count, 0);
}

#[test]
fn in_memory_index_searches_cards_by_related_id_fragments() {
    let index = InMemoryConversationIndex::new().expect("create conversation index");
    let session_id = format!("conversation-session-{}", "1".repeat(64));
    let turn_id = format!("conversation-turn-{}", "3".repeat(64));
    let part_id = format!("conversation-part-{}", "4".repeat(64));
    let block_id = format!("{part_id}-answer");
    index
        .replace_documents(&[ConversationSearchDocument::scoped_card(
            "session",
            &session_id,
            &block_id,
            "answer",
            "Unrelated title",
            "Content without hexadecimal identifiers",
            "codex",
            "codex-live",
            "/tmp/project",
            &turn_id,
            &part_id,
        )])
        .expect("index conversation card");

    for fragment in ["11111111", "33333333", "44444444"] {
        let matches = index
            .search_cards(&ConversationCardQuery {
                query: fragment.to_string(),
                record_kind: "session".to_string(),
                card_kinds: Vec::new(),
                semantic_roles: Vec::new(),
                include_prompts: true,
                include_cards: true,
                include_answers: true,
                limit: 20,
                offset: 0,
                adapter_id: None,
                source_id: None,
                project_path: None,
            })
            .expect("search card by id fragment");
        assert_eq!(matches.total_count, 1, "fragment {fragment}");
        assert_eq!(matches.hits[0].document_id, block_id);
    }
}

#[test]
fn in_memory_index_filters_dynamic_card_kinds_and_semantic_roles() {
    let index = InMemoryConversationIndex::new().expect("create conversation index");
    index
        .replace_documents(&[
            ConversationSearchDocument::scoped_document(
                "card",
                "session",
                "session-1",
                "turn-1:reasoning",
                "claude-code.reasoning",
                "reasoning",
                "Claude",
                "shared reasoning evidence",
                "claude-code",
                "source-1",
                "/tmp/project",
                "turn-1",
                "part-1",
            ),
            ConversationSearchDocument::scoped_document(
                "card",
                "session",
                "session-2",
                "turn-2:reasoning",
                "codex.analysis",
                "reasoning",
                "Codex",
                "shared reasoning evidence",
                "codex",
                "source-2",
                "/tmp/project",
                "turn-2",
                "part-2",
            ),
        ])
        .expect("index dynamic cards");

    let exact = index
        .search_cards(&ConversationCardQuery {
            query: "reasoning evidence".to_string(),
            record_kind: "session".to_string(),
            card_kinds: vec!["claude-code.reasoning".to_string()],
            semantic_roles: Vec::new(),
            include_prompts: false,
            include_cards: true,
            include_answers: true,
            limit: 20,
            offset: 0,
            adapter_id: None,
            source_id: None,
            project_path: None,
        })
        .expect("search exact custom kind");
    assert_eq!(exact.total_count, 1);
    assert_eq!(exact.hits[0].card_type, "claude-code.reasoning");

    let semantic = index
        .search_cards(&ConversationCardQuery {
            query: "reasoning evidence".to_string(),
            record_kind: "session".to_string(),
            card_kinds: Vec::new(),
            semantic_roles: vec!["reasoning".to_string()],
            include_prompts: false,
            include_cards: true,
            include_answers: true,
            limit: 20,
            offset: 0,
            adapter_id: None,
            source_id: None,
            project_path: None,
        })
        .expect("search semantic role across adapters");
    assert_eq!(semantic.total_count, 2);
    assert_eq!(
        semantic.content_type_counts.get("claude-code.reasoning"),
        Some(&1)
    );
    assert_eq!(semantic.content_type_counts.get("codex.analysis"), Some(&1));
    assert_eq!(semantic.semantic_role_counts.get("reasoning"), Some(&2));
}

#[test]
fn empty_and_non_empty_indexes_consistently_reject_unsearchable_queries() {
    let empty_index = InMemoryConversationIndex::new().expect("create empty index");
    let non_empty_index = InMemoryConversationIndex::new().expect("create non-empty index");
    non_empty_index
        .replace_documents(&[ConversationSearchDocument::scoped_document(
            "card",
            "session",
            "session-1",
            "turn-1:answer",
            "card",
            "answer",
            "title",
            "content",
            "adapter",
            "source",
            "/tmp",
            "turn-1",
            "part-1",
        )])
        .expect("index doc");

    let query = ConversationCardQuery {
        query: "???".to_string(),
        record_kind: "session".to_string(),
        card_kinds: Vec::new(),
        semantic_roles: Vec::new(),
        include_prompts: true,
        include_cards: true,
        include_answers: true,
        limit: 10,
        offset: 0,
        adapter_id: None,
        source_id: None,
        project_path: None,
    };

    let empty_err = empty_index
        .search_cards(&query)
        .expect_err("empty index must reject query without searchable terms");
    let non_empty_err = non_empty_index
        .search_cards(&query)
        .expect_err("non-empty index must reject query without searchable terms");

    match (empty_err, non_empty_err) {
        (InfraError::Validation(msg1), InfraError::Validation(msg2)) => {
            assert_eq!(msg1, "conversation search query has no searchable terms");
            assert_eq!(msg2, "conversation search query has no searchable terms");
        }
        (err1, err2) => panic!("expected Validation error for both, got ({err1:?}, {err2:?})"),
    }
}

/// 子代理会话的正文命中必须在检索层归集到可见父会话，且只归集一次。
#[test]
fn session_search_aggregates_child_hits_to_the_visible_parent() {
    let index = InMemoryConversationIndex::new().expect("create in-memory index");
    let child = ConversationSearchDocument::scoped_card(
        "session",
        "child-session",
        "child-session:answer",
        "answer",
        "",
        "nested execution conclusion",
        "",
        "",
        "",
        "",
        "",
    )
    .with_session_scope("Child", Some("parent-session"));
    let parent = ConversationSearchDocument::scoped_card(
        "session",
        "parent-session",
        "parent-session:answer",
        "answer",
        "",
        "parent conclusion",
        "",
        "",
        "",
        "",
        "",
    )
    .with_session_scope("Parent", None);
    index
        .replace_documents(&[child, parent])
        .expect("index documents");

    let aggregated = index
        .search_session_ids(&ConversationSessionQuery {
            query: "nested execution".to_string(),
            record_kind: "session".to_string(),
            adapter_id: None,
            source_id: None,
            project_path: None,
            aggregate_to_parent: true,
        })
        .expect("search sessions with aggregation");
    assert_eq!(aggregated, vec!["parent-session".to_string()]);

    let direct = index
        .search_session_ids(&ConversationSessionQuery {
            query: "nested execution".to_string(),
            record_kind: "session".to_string(),
            adapter_id: None,
            source_id: None,
            project_path: None,
            aggregate_to_parent: false,
        })
        .expect("search sessions without aggregation");
    assert_eq!(direct, vec!["child-session".to_string()]);
}

/// 固定骨架的对称过滤：`include_answers` 只影响轮次最终回答，不牵连其它卡片。
#[test]
fn in_memory_index_excludes_turn_answers_only_when_requested() {
    let index = InMemoryConversationIndex::new().expect("create conversation index");
    index
        .replace_documents(&[
            ConversationSearchDocument::scoped_document(
                "prompt",
                "session",
                "session-1",
                "turn-1-prompt",
                "prompt",
                "",
                "Plan the release",
                "shared evidence",
                "",
                "",
                "",
                "",
                "",
            ),
            ConversationSearchDocument::scoped_document(
                "card",
                "session",
                "session-1",
                "turn-1:answer",
                "answer",
                "answer",
                "Plan the release",
                "shared evidence",
                "",
                "",
                "",
                "",
                "",
            ),
            ConversationSearchDocument::scoped_document(
                "card",
                "session",
                "session-1",
                "turn-1:plan",
                "codex.plan",
                "plan",
                "Plan the release",
                "shared evidence",
                "",
                "",
                "",
                "",
                "",
            ),
        ])
        .expect("index documents");

    let search = |include_answers: bool,
                  include_prompts: bool,
                  include_cards: bool,
                  card_kinds: Vec<String>| {
        index
            .search_cards(&ConversationCardQuery {
                query: "shared evidence".to_string(),
                record_kind: "session".to_string(),
                card_kinds,
                semantic_roles: Vec::new(),
                include_prompts,
                include_cards,
                include_answers,
                limit: 20,
                offset: 0,
                adapter_id: None,
                source_id: None,
                project_path: None,
            })
            .expect("search cards")
    };

    let defaults = search(true, true, true, Vec::new());
    assert_eq!(defaults.total_count, 3);

    let without_answers = search(false, true, true, Vec::new());
    assert_eq!(without_answers.total_count, 2);
    assert!(without_answers
        .hits
        .iter()
        .all(|hit| hit.card_type != "answer"));
    assert!(without_answers
        .hits
        .iter()
        .any(|hit| hit.card_type == "codex.plan"));
    assert_eq!(without_answers.content_type_counts.get("answer"), None);
    assert_eq!(
        without_answers.content_type_counts.get("codex.plan"),
        Some(&1)
    );
    assert_eq!(without_answers.semantic_role_counts.get("answer"), None);

    // 与 `include_prompts` 互不影响：排除回答后仍可只取卡片。
    let cards_only = search(false, false, true, Vec::new());
    assert_eq!(cards_only.total_count, 1);
    assert_eq!(cards_only.hits[0].card_type, "codex.plan");

    // 与显式卡片过滤叠加：排除回答时连显式点名也不要。
    let conflicting = search(false, false, true, vec!["answer".to_string()]);
    assert_eq!(conflicting.total_count, 0);

    // 对称骨架：关闭过程卡片后仍可单独检索 Answer 或 Prompt + Answer。
    let answers_only = search(true, false, false, Vec::new());
    assert_eq!(answers_only.total_count, 1);
    assert_eq!(answers_only.hits[0].card_type, "answer");

    let prompt_and_answer = search(true, true, false, Vec::new());
    assert_eq!(prompt_and_answer.total_count, 2);
    assert!(prompt_and_answer
        .hits
        .iter()
        .all(|hit| hit.card_type != "codex.plan"));
}

#[test]
fn in_memory_index_unions_card_kinds_and_semantic_roles_and_normalizes_keys() {
    let index = InMemoryConversationIndex::new().expect("create conversation index");
    index
        .replace_documents(&[
            ConversationSearchDocument::scoped_document(
                "card",
                "session",
                "session-1",
                "turn-1:answer",
                "answer",
                "answer",
                "Answer",
                "union evidence",
                "codex",
                "s1",
                "/tmp",
                "turn-1",
                "p1",
            ),
            ConversationSearchDocument::scoped_document(
                "card",
                "session",
                "session-1",
                "turn-1:plan",
                "codex.plan",
                "plan",
                "Plan",
                "union evidence",
                "codex",
                "s1",
                "/tmp",
                "turn-1",
                "p2",
            ),
            ConversationSearchDocument::scoped_document(
                "card",
                "session",
                "session-2",
                "turn-2:mcp",
                "antigravity.mcp",
                "mcp",
                "MCP",
                "union evidence",
                "antigravity",
                "s2",
                "/tmp",
                "turn-2",
                "p3",
            ),
            ConversationSearchDocument::scoped_document(
                "card",
                "session",
                "session-3",
                "turn-3:diff",
                "drifted.file_change",
                "file_change",
                "Diff",
                "union evidence",
                "drifted",
                "s3",
                "/tmp",
                "turn-3",
                "p4",
            ),
        ])
        .expect("index union documents");

    // 共有语义角色 + 专属/Answer 卡片种类多选应取并集。
    let union = index
        .search_cards(&ConversationCardQuery {
            query: "union evidence".to_string(),
            record_kind: "session".to_string(),
            card_kinds: vec!["answer".to_string(), "antigravity.mcp".to_string()],
            semantic_roles: vec!["plan".to_string()],
            include_prompts: false,
            include_cards: true,
            include_answers: true,
            limit: 20,
            offset: 0,
            adapter_id: None,
            source_id: None,
            project_path: None,
        })
        .expect("search union filters");
    assert_eq!(union.total_count, 3);

    // 归一化语义角色查询同时命中 `file_change` 与 `file-change`。
    let normalized = index
        .search_cards(&ConversationCardQuery {
            query: "union evidence".to_string(),
            record_kind: "session".to_string(),
            card_kinds: Vec::new(),
            semantic_roles: vec!["file-change".to_string()],
            include_prompts: false,
            include_cards: true,
            include_answers: true,
            limit: 20,
            offset: 0,
            adapter_id: None,
            source_id: None,
            project_path: None,
        })
        .expect("search normalized semantic role");
    assert_eq!(normalized.total_count, 1);
    assert_eq!(normalized.hits[0].card_type, "drifted.file_change");
}
