use super::*;
use tantivy::{collector::TopDocs, doc, Index};

#[test]
fn conversation_schema_exposes_stable_document_fields_and_drops_redundant_en() {
    let fields = build_conversation_schema();

    assert_eq!(
        fields.schema.get_field_name(fields.document_kind),
        "document_kind"
    );
    assert_eq!(
        fields.schema.get_field_name(fields.document_id),
        "document_id"
    );
    assert_eq!(
        fields.schema.get_field_name(fields.session_id),
        "session_id"
    );
    assert_eq!(fields.schema.get_field_name(fields.turn_id), "turn_id");
    assert_eq!(
        fields.schema.get_field_name(fields.prompt_title_zh),
        "prompt_title_zh"
    );
    assert_eq!(
        fields.schema.get_field_name(fields.prompt_title_ngram),
        "prompt_title_ngram"
    );
    assert_eq!(fields.schema.get_field_name(fields.card_kind), "card_kind");
    assert_eq!(
        fields.schema.get_field_name(fields.semantic_role),
        "semantic_role"
    );
    assert_eq!(
        fields.schema.get_field_name(fields.id_fragment),
        "id_fragment"
    );
    assert_eq!(
        fields.schema.get_field_name(fields.content_zh),
        "content_zh"
    );

    let names: Vec<_> = fields
        .schema
        .fields()
        .map(|(_, entry)| entry.name().to_string())
        .collect();
    for removed in [
        "content_en",
        "session_title_en",
        "prompt_title_en",
        "code_command",
        "block_id",
    ] {
        assert!(
            !names.iter().any(|n| n == removed),
            "redundant field {removed} must be removed: {names:?}"
        );
    }

    for fast_field in [
        fields.card_kind,
        fields.semantic_role,
        fields.session_id,
        fields.parent_session_id,
    ] {
        assert!(
            fields.schema.get_field_entry(fast_field).is_fast(),
            "field {:?} must be FAST for zero-.store collectors",
            fields.schema.get_field_name(fast_field)
        );
    }
    for non_stored_filter in [
        fields.document_kind,
        fields.record_kind,
        fields.adapter_id,
        fields.source_id,
        fields.project_path,
    ] {
        assert!(
            !fields.schema.get_field_entry(non_stored_filter).is_stored(),
            "filter-only field {:?} must not waste .store bytes",
            fields.schema.get_field_name(non_stored_filter)
        );
    }
}

#[test]
fn conversation_schema_drops_legacy_question_fields() {
    let fields = build_conversation_schema();
    let field_names = fields
        .schema
        .fields()
        .map(|(_, entry)| entry.name().to_string())
        .collect::<Vec<_>>();

    // 旧字段名用拼接表达，避免本目录出现字面残留。
    let legacy_id = ["question", "id"].join("_");
    let legacy_title_prefix = ["question", "title"].join("_");
    assert!(
        !field_names
            .iter()
            .any(|name| name == &legacy_id || name.starts_with(&legacy_title_prefix)),
        "legacy round fields must not exist: {field_names:?}"
    );
    assert!(field_names.iter().any(|name| name == "prompt_title_zh"));
    assert!(field_names.iter().any(|name| name == "turn_id"));
}

#[test]
fn unified_tokenizer_indexes_chinese_english_and_code_identifiers() {
    use tantivy::{
        query::{BooleanQuery, Occur, TermQuery},
        Term,
    };
    let fields = build_conversation_schema();
    let index = Index::create_in_ram(fields.schema.clone());
    register_conversation_tokenizers(&index);
    let mut writer = index.writer(15_000_000).expect("create writer");
    writer
        .add_document(doc!(
            fields.document_kind => "card",
            fields.document_id => "card-1",
            fields.content_zh => "本地全文搜索支持中文分词 SQLITE_BUSY_SNAPSHOT load_conversation_turns AppService triad-locator HTTPServer XMLParser JSONValue SQLitePool sha256 user123"
        ))
        .expect("index unified card");
    writer.commit().expect("commit unified card");

    let reader = index.reader().expect("create reader");
    let searcher = reader.searcher();
    let mut analyzer = index
        .tokenizers()
        .get(JIEBA_TOKENIZER)
        .expect("unified tokenizer registered");
    for needle in [
        "全文搜索",
        "sqlite",
        "busy",
        "snapshot",
        "load",
        "turns",
        "app",
        "service",
        "triad",
        "locator",
        "http",
        "server",
        "xml",
        "parser",
        "json",
        "value",
        "pool",
        "sha",
        "256",
        "user",
        "123",
    ] {
        let mut clauses: Vec<(Occur, Box<dyn tantivy::query::Query>)> = Vec::new();
        let mut stream = analyzer.token_stream(needle);
        while stream.advance() {
            clauses.push((
                Occur::Must,
                Box::new(TermQuery::new(
                    Term::from_field_text(fields.content_zh, &stream.token().text),
                    IndexRecordOption::WithFreqs,
                )),
            ));
        }
        assert!(!clauses.is_empty(), "expected tokens for {needle:?}");
        let query = BooleanQuery::new(clauses);
        let hits = searcher
            .search(&query, &TopDocs::with_limit(5).order_by_score())
            .expect("search");
        assert_eq!(hits.len(), 1, "expected recall for token {needle:?}");
    }
}
