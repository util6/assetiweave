use std::collections::BTreeSet;

use tantivy::{
    query::{BooleanQuery, BoostQuery, Occur, Query, TermQuery},
    schema::{IndexRecordOption, TantivyDocument, Value},
    tokenizer::TokenStream,
    Index, Term,
};

use super::engine::ConversationCardQuery;
use super::schema::{ConversationSearchSchema, JIEBA_TOKENIZER};
use crate::backend::domain::{conversation_id_fragment, conversation_id_search_term};
use crate::backend::infrastructure::{InfraError, InfraResult};

pub(super) fn build_card_query(
    index: &Index,
    fields: &ConversationSearchSchema,
    query: &str,
    request: &ConversationCardQuery,
) -> InfraResult<BooleanQuery> {
    let mut clauses: Vec<(Occur, Box<dyn Query>)> =
        vec![exact_clause(fields.record_kind, &request.record_kind)];
    // Session 文档与 Prompt/Card 文档共用一代索引，卡片检索必须显式排除它，
    // 否则 `include_prompts && include_cards` 时会把会话文档当成命中返回。
    clauses.push((
        Occur::MustNot,
        Box::new(TermQuery::new(
            Term::from_field_text(fields.document_kind, "session"),
            IndexRecordOption::Basic,
        )),
    ));
    let has_card_filters = !request.card_kinds.is_empty() || !request.semantic_roles.is_empty();
    let mut doc_branches: Vec<(Occur, Box<dyn Query>)> = Vec::new();
    if request.include_prompts {
        doc_branches.push(exact_should_clause(fields.document_kind, "prompt"));
    }
    if request.include_cards {
        if has_card_filters {
            // `card_kinds`（独占/Answer）与 `semantic_roles`（共有）属于并集多选过滤。
            let mut filter_should_clauses = Vec::new();
            for kind in &request.card_kinds {
                filter_should_clauses.push(exact_should_clause(fields.card_kind, kind));
                if crate::backend::domain::is_answer_card_kind(kind) {
                    filter_should_clauses.push(exact_should_clause(
                        fields.semantic_role,
                        crate::backend::domain::ANSWER_SEMANTIC_ROLE,
                    ));
                }
            }
            for role in &request.semantic_roles {
                for term in semantic_role_query_terms(role) {
                    filter_should_clauses.push(exact_should_clause(fields.semantic_role, &term));
                }
            }
            let card_query = Box::new(BooleanQuery::new(vec![
                exact_clause(fields.document_kind, "card"),
                (
                    Occur::Must,
                    Box::new(BooleanQuery::new(filter_should_clauses)),
                ),
            ])) as Box<dyn Query>;
            doc_branches.push((Occur::Should, card_query));
        } else {
            doc_branches.push(exact_should_clause(fields.document_kind, "card"));
        }
    } else if request.include_answers {
        // 关闭过程卡片但显式包含轮次回答时，只允许命中的 card 文档落入 Answer 骨架。
        let answer_only_card_query = Box::new(BooleanQuery::new(vec![
            exact_clause(fields.document_kind, "card"),
            (Occur::Must, answer_match_query(fields)),
        ])) as Box<dyn Query>;
        doc_branches.push((Occur::Should, answer_only_card_query));
    }

    match doc_branches.len() {
        0 => clauses.push(exact_clause(fields.document_kind, "__none__")),
        1 => {
            let (_, query) = doc_branches.pop().expect("single branch");
            clauses.push((Occur::Must, query));
        }
        _ => clauses.push((Occur::Must, Box::new(BooleanQuery::new(doc_branches)))),
    }

    if !request.include_answers {
        // 固定骨架的对称过滤：`include_answers=false` 一律排除轮次最终回答，
        // 即使调用方在卡片/角色过滤里显式点名 `answer` 也以排除为准，结果确定。
        clauses.push((Occur::MustNot, answer_match_query(fields)));
    }
    if let Some(adapter_id) = request.adapter_id.as_deref() {
        clauses.push(exact_clause(fields.adapter_id, adapter_id));
    }
    if let Some(source_id) = request.source_id.as_deref() {
        clauses.push(exact_clause(fields.source_id, source_id));
    }
    if let Some(project_path) = request.project_path.as_deref() {
        clauses.push(exact_clause(fields.project_path, project_path));
    }

    if let Some(id_fragment) =
        conversation_id_search_term(query).map(|value| conversation_id_fragment(&value))
    {
        clauses.push((
            Occur::Must,
            Box::new(TermQuery::new(
                Term::from_field_text(fields.id_fragment, &id_fragment),
                IndexRecordOption::Basic,
            )),
        ));
        return Ok(BooleanQuery::new(clauses));
    }

    let jieba_tokens = tokens_for(index, JIEBA_TOKENIZER, query)?;
    let mut lexical_branches = Vec::new();
    if !jieba_tokens.is_empty() {
        lexical_branches.push((
            Occur::Should,
            Box::new(text_branch(
                &jieba_tokens,
                fields.content_zh,
                fields.prompt_title_zh,
            )) as Box<dyn Query>,
        ));
    }
    if lexical_branches.is_empty() {
        return Err(InfraError::Validation(
            "conversation search query has no searchable terms".to_string(),
        ));
    }
    let normalized = query.trim().to_lowercase();
    if let Some(ngram_clause) = title_ngram_clause(fields.prompt_title_ngram, &normalized, 0.6) {
        lexical_branches.push(ngram_clause);
    }
    clauses.push((Occur::Must, Box::new(BooleanQuery::new(lexical_branches))));
    Ok(BooleanQuery::new(clauses))
}

pub fn tokens_for(index: &Index, tokenizer_name: &str, query: &str) -> InfraResult<Vec<String>> {
    let mut tokens = BTreeSet::new();
    let mut analyzer = index.tokenizers().get(tokenizer_name).ok_or_else(|| {
        InfraError::External(format!("missing conversation tokenizer: {tokenizer_name}"))
    })?;
    let mut stream = analyzer.token_stream(query);
    while stream.advance() {
        let text = stream.token().text.trim().to_lowercase();
        if !text.is_empty() && text.chars().any(|c| c.is_alphanumeric()) {
            tokens.insert(text);
        }
    }
    Ok(tokens.into_iter().take(32).collect())
}

fn exact_clause(field: tantivy::schema::Field, value: &str) -> (Occur, Box<dyn Query>) {
    (
        Occur::Must,
        Box::new(TermQuery::new(
            Term::from_field_text(field, value),
            IndexRecordOption::Basic,
        )),
    )
}

fn exact_should_clause(field: tantivy::schema::Field, value: &str) -> (Occur, Box<dyn Query>) {
    let (_, query) = exact_clause(field, value);
    (Occur::Should, query)
}

fn answer_match_query(fields: &ConversationSearchSchema) -> Box<dyn Query> {
    Box::new(BooleanQuery::new(vec![
        exact_should_clause(
            fields.semantic_role,
            crate::backend::domain::ANSWER_SEMANTIC_ROLE,
        ),
        exact_should_clause(
            fields.card_kind,
            crate::backend::domain::ANSWER_SEMANTIC_ROLE,
        ),
    ]))
}

fn semantic_role_query_terms(role: &str) -> BTreeSet<String> {
    let mut terms = BTreeSet::new();
    let trimmed = role.trim();
    if trimmed.is_empty() {
        return terms;
    }
    terms.insert(trimmed.to_string());
    let normalized = crate::backend::domain::normalize_conversation_semantic_key(trimmed);
    if !normalized.is_empty() {
        terms.insert(normalized.replace('-', "_"));
        terms.insert(normalized);
    }
    terms
}

fn text_should_clause(
    field: tantivy::schema::Field,
    value: &str,
    boost: f32,
) -> (Occur, Box<dyn Query>) {
    let query = TermQuery::new(
        Term::from_field_text(field, value),
        IndexRecordOption::WithFreqs,
    );
    (
        Occur::Should,
        Box::new(BoostQuery::new(Box::new(query), boost)),
    )
}

/// Compact 2/3-gram title substring matcher:
/// - 2-char queries match the 2-gram term directly.
/// - 3..=15-char queries require every sliding 3-gram window (`Occur::Must`)
///   so interior substrings (e.g. `"antiv"`) match without storing 2..=15 ngrams.
fn title_ngram_clause(
    field: tantivy::schema::Field,
    normalized: &str,
    boost: f32,
) -> Option<(Occur, Box<dyn Query>)> {
    let chars: Vec<char> = normalized.chars().collect();
    match chars.len() {
        2 => {
            let query = TermQuery::new(
                Term::from_field_text(field, normalized),
                IndexRecordOption::Basic,
            );
            Some((
                Occur::Should,
                Box::new(BoostQuery::new(Box::new(query), boost)),
            ))
        }
        3..=15 => {
            let mut must_terms: Vec<(Occur, Box<dyn Query>)> = Vec::new();
            let mut seen = BTreeSet::new();
            for win in chars.windows(3) {
                let gram: String = win.iter().collect();
                if seen.insert(gram.clone()) {
                    must_terms.push((
                        Occur::Must,
                        Box::new(TermQuery::new(
                            Term::from_field_text(field, &gram),
                            IndexRecordOption::Basic,
                        )),
                    ));
                }
            }
            Some((
                Occur::Should,
                Box::new(BoostQuery::new(
                    Box::new(BooleanQuery::new(must_terms)),
                    boost,
                )),
            ))
        }
        _ => None,
    }
}

fn text_branch(
    tokens: &[String],
    content_field: tantivy::schema::Field,
    title_field: tantivy::schema::Field,
) -> BooleanQuery {
    BooleanQuery::new(
        tokens
            .iter()
            .map(|token| {
                (
                    Occur::Must,
                    Box::new(BooleanQuery::new(vec![
                        text_should_clause(content_field, token, 3.0),
                        text_should_clause(title_field, token, 3.5),
                    ])) as Box<dyn Query>,
                )
            })
            .collect(),
    )
}

/// Session 列表检索的查询：返回会话身份。
///
/// 刻意不限制 `document_kind`：Session 文档承载会话级聚合正文，Turn 级文档承载
/// 逐条正文；只要任一处命中，会话就应该出现在列表里。这条口径必须与事实回退
/// 完全一致（回退也是逐条文档比对），否则同一句话会在索引态与回退态给出不同结果。
pub(super) fn build_session_query(
    index: &Index,
    fields: &ConversationSearchSchema,
    query: &str,
    request: &super::engine::ConversationSessionQuery,
) -> InfraResult<BooleanQuery> {
    let mut clauses: Vec<(Occur, Box<dyn Query>)> =
        vec![exact_clause(fields.record_kind, &request.record_kind)];
    if let Some(adapter_id) = request.adapter_id.as_deref() {
        clauses.push(exact_clause(fields.adapter_id, adapter_id));
    }
    if let Some(source_id) = request.source_id.as_deref() {
        clauses.push(exact_clause(fields.source_id, source_id));
    }
    if let Some(project_path) = request.project_path.as_deref() {
        clauses.push(exact_clause(fields.project_path, project_path));
    }

    if let Some(id_fragment) =
        conversation_id_search_term(query).map(|value| conversation_id_fragment(&value))
    {
        clauses.push((
            Occur::Must,
            Box::new(TermQuery::new(
                Term::from_field_text(fields.id_fragment, &id_fragment),
                IndexRecordOption::Basic,
            )),
        ));
        return Ok(BooleanQuery::new(clauses));
    }

    let mut lexical_branches: Vec<(Occur, Box<dyn Query>)> = Vec::new();
    let jieba_tokens = tokens_for(index, JIEBA_TOKENIZER, query)?;
    if !jieba_tokens.is_empty() {
        lexical_branches.push((
            Occur::Should,
            Box::new(text_branch(
                &jieba_tokens,
                fields.content_zh,
                fields.session_title_zh,
            )) as Box<dyn Query>,
        ));
    }
    if lexical_branches.is_empty() {
        return Err(InfraError::Validation(
            "conversation search query has no searchable terms".to_string(),
        ));
    }
    let normalized = query.trim().to_lowercase();
    if let Some(ngram_clause) = title_ngram_clause(fields.session_title_ngram, &normalized, 0.6) {
        lexical_branches.push(ngram_clause);
    }
    clauses.push((Occur::Must, Box::new(BooleanQuery::new(lexical_branches))));
    Ok(BooleanQuery::new(clauses))
}

pub(super) fn stored_text(
    document: &TantivyDocument,
    field: tantivy::schema::Field,
) -> InfraResult<String> {
    document
        .get_first(field)
        .and_then(|value| value.as_str())
        .map(str::to_string)
        .ok_or_else(|| {
            InfraError::External(
                "conversation search index document is missing a stored field".to_string(),
            )
        })
}

pub(super) fn score_to_integer(score: f32) -> usize {
    (score.max(0.0) * 1_000.0).round().max(1.0) as usize
}
