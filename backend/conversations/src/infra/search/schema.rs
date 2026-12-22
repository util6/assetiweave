use std::collections::VecDeque;

use tantivy::{
    schema::{
        Field, IndexRecordOption, Schema, TextFieldIndexing, TextOptions, FAST, STORED, STRING,
    },
    tokenizer::{
        LowerCaser, NgramTokenizer, TextAnalyzer, Token, TokenFilter, TokenStream, Tokenizer,
    },
    Index,
};
use tantivy_jieba::JiebaTokenizer;

pub(super) const JIEBA_TOKENIZER: &str = "conversation_jieba";
pub(super) const NGRAM_TOKENIZER: &str = "conversation_ngram";
pub(super) const TITLE_NGRAM_MAX_CHARS: usize = 64;

/// Splits pure-ASCII code identifiers containing separators (`_`, `-`, `.`, `/`, `:`)
/// or `CamelCase` boundaries into sub-tokens while preserving the original token.
/// Non-ASCII and simple single-word tokens pass straight through untouched.
#[derive(Clone, Default)]
struct CodeIdentifierSplitFilter;

impl TokenFilter for CodeIdentifierSplitFilter {
    type Tokenizer<T: Tokenizer> = CodeIdentifierSplitTokenizer<T>;

    fn transform<T: Tokenizer>(self, tokenizer: T) -> Self::Tokenizer<T> {
        CodeIdentifierSplitTokenizer { inner: tokenizer }
    }
}

#[derive(Clone)]
struct CodeIdentifierSplitTokenizer<T> {
    inner: T,
}

impl<T: Tokenizer> Tokenizer for CodeIdentifierSplitTokenizer<T> {
    type TokenStream<'a> = CodeIdentifierSplitStream<T::TokenStream<'a>>;

    fn token_stream<'a>(&'a mut self, text: &'a str) -> Self::TokenStream<'a> {
        CodeIdentifierSplitStream {
            inner: self.inner.token_stream(text),
            pending: VecDeque::new(),
            current: Token::default(),
        }
    }
}

struct CodeIdentifierSplitStream<S> {
    inner: S,
    pending: VecDeque<Token>,
    current: Token,
}

fn split_code_subtokens(raw: &str) -> Vec<String> {
    if raw.len() < 3 || !raw.is_ascii() {
        return Vec::new();
    }
    let has_sep = raw
        .bytes()
        .any(|b| matches!(b, b'_' | b'-' | b'.' | b'/' | b':'));
    let has_camel = raw.as_bytes().windows(2).any(|w| {
        (w[0].is_ascii_lowercase() && w[1].is_ascii_uppercase())
            || (w[0].is_ascii_digit() && w[1].is_ascii_alphabetic())
            || (w[0].is_ascii_alphabetic() && w[1].is_ascii_digit())
    }) || raw.as_bytes().windows(3).any(|w| {
        w[0].is_ascii_uppercase() && w[1].is_ascii_uppercase() && w[2].is_ascii_lowercase()
    });
    if !has_sep && !has_camel {
        return Vec::new();
    }
    let mut parts = Vec::new();
    let mut buf = String::new();
    let bytes = raw.as_bytes();
    for (idx, &b) in bytes.iter().enumerate() {
        if matches!(b, b'_' | b'-' | b'.' | b'/' | b':') {
            if !buf.is_empty() {
                parts.push(std::mem::take(&mut buf));
            }
            continue;
        }
        if idx > 0 && !buf.is_empty() {
            let prev = bytes[idx - 1];
            let next_lower = bytes.get(idx + 1).is_some_and(|n| n.is_ascii_lowercase());
            let boundary = (prev.is_ascii_lowercase() && b.is_ascii_uppercase())
                || (prev.is_ascii_uppercase() && b.is_ascii_uppercase() && next_lower)
                || (prev.is_ascii_digit() && b.is_ascii_alphabetic())
                || (prev.is_ascii_alphabetic() && b.is_ascii_digit());
            if boundary {
                parts.push(std::mem::take(&mut buf));
            }
        }
        if b.is_ascii_alphanumeric() {
            buf.push(b as char);
        } else if !buf.is_empty() {
            parts.push(std::mem::take(&mut buf));
        }
    }
    if !buf.is_empty() {
        parts.push(buf);
    }
    let lowered_orig = raw.to_ascii_lowercase();
    parts.retain(|p| !p.is_empty() && p.to_ascii_lowercase() != lowered_orig);
    parts
}

impl<S: TokenStream> TokenStream for CodeIdentifierSplitStream<S> {
    fn advance(&mut self) -> bool {
        if let Some(next) = self.pending.pop_front() {
            self.current = next;
            return true;
        }
        if !self.inner.advance() {
            return false;
        }
        let orig = self.inner.token().clone();
        let subtokens = split_code_subtokens(&orig.text);
        for sub in subtokens {
            self.pending.push_back(Token {
                offset_from: orig.offset_from,
                offset_to: orig.offset_to,
                position: orig.position,
                text: sub,
                position_length: orig.position_length,
            });
        }
        self.current = orig;
        true
    }

    fn token(&self) -> &Token {
        &self.current
    }

    fn token_mut(&mut self) -> &mut Token {
        &mut self.current
    }
}

pub(super) fn truncate_title_for_ngram(title: &str) -> &str {
    match title.char_indices().nth(TITLE_NGRAM_MAX_CHARS) {
        Some((byte_idx, _)) => &title[..byte_idx],
        None => title,
    }
}

#[derive(Clone)]
pub(super) struct ConversationSearchSchema {
    pub(super) schema: Schema,
    pub(super) document_kind: Field,
    pub(super) document_id: Field,
    pub(super) record_kind: Field,
    pub(super) session_id: Field,
    /// 子代理会话的可见父会话 ID；根会话为空。
    /// FAST 列允许列表检索直接从列存归集到父会话，零 `.store` 解压。
    pub(super) parent_session_id: Field,
    pub(super) turn_id: Field,
    pub(super) part_id: Field,
    pub(super) id_fragment: Field,
    pub(super) card_kind: Field,
    pub(super) semantic_role: Field,
    pub(super) adapter_id: Field,
    pub(super) source_id: Field,
    pub(super) project_path: Field,
    pub(super) session_title_zh: Field,
    pub(super) session_title_ngram: Field,
    pub(super) prompt_title_zh: Field,
    pub(super) prompt_title_ngram: Field,
    pub(super) content_zh: Field,
}

pub(super) fn build_conversation_schema() -> ConversationSearchSchema {
    let mut builder = Schema::builder();
    let document_kind = builder.add_text_field("document_kind", STRING);
    let document_id = builder.add_text_field("document_id", STRING | STORED);
    let record_kind = builder.add_text_field("record_kind", STRING);
    let session_id = builder.add_text_field("session_id", STRING | STORED | FAST);
    let parent_session_id = builder.add_text_field("parent_session_id", STRING | STORED | FAST);
    let turn_id = builder.add_text_field("turn_id", STRING | STORED);
    let part_id = builder.add_text_field("part_id", STRING | STORED);
    let id_fragment = builder.add_text_field("id_fragment", STRING);
    let card_kind = builder.add_text_field("card_kind", STRING | STORED | FAST);
    let semantic_role = builder.add_text_field("semantic_role", STRING | STORED | FAST);
    let adapter_id = builder.add_text_field("adapter_id", STRING);
    let source_id = builder.add_text_field("source_id", STRING);
    let project_path = builder.add_text_field("project_path", STRING);
    let session_title_zh =
        builder.add_text_field("session_title_zh", indexed_text_freqs(JIEBA_TOKENIZER));
    let session_title_ngram =
        builder.add_text_field("session_title_ngram", indexed_text_basic(NGRAM_TOKENIZER));
    let prompt_title_zh =
        builder.add_text_field("prompt_title_zh", indexed_text_freqs(JIEBA_TOKENIZER));
    let prompt_title_ngram =
        builder.add_text_field("prompt_title_ngram", indexed_text_basic(NGRAM_TOKENIZER));
    let content_zh = builder.add_text_field("content_zh", indexed_text_freqs(JIEBA_TOKENIZER));

    ConversationSearchSchema {
        schema: builder.build(),
        document_kind,
        document_id,
        record_kind,
        session_id,
        parent_session_id,
        turn_id,
        part_id,
        id_fragment,
        card_kind,
        semantic_role,
        adapter_id,
        source_id,
        project_path,
        session_title_zh,
        session_title_ngram,
        prompt_title_zh,
        prompt_title_ngram,
        content_zh,
    }
}

pub(super) fn register_conversation_tokenizers(index: &Index) {
    let unified = TextAnalyzer::builder(JiebaTokenizer::with_ordinal_position_mode(true))
        .filter(CodeIdentifierSplitFilter)
        .filter(LowerCaser)
        .build();
    index.tokenizers().register(JIEBA_TOKENIZER, unified);
    let ngram = TextAnalyzer::builder(NgramTokenizer::new(2, 3, false).expect("valid ngram range"))
        .filter(LowerCaser)
        .build();
    index.tokenizers().register(NGRAM_TOKENIZER, ngram);
}

fn indexed_text_freqs(tokenizer: &'static str) -> TextOptions {
    TextOptions::default().set_indexing_options(
        TextFieldIndexing::default()
            .set_tokenizer(tokenizer)
            .set_index_option(IndexRecordOption::WithFreqs),
    )
}

fn indexed_text_basic(tokenizer: &'static str) -> TextOptions {
    TextOptions::default().set_indexing_options(
        TextFieldIndexing::default()
            .set_tokenizer(tokenizer)
            .set_index_option(IndexRecordOption::Basic),
    )
}

#[cfg(test)]
#[path = "schema_tests.rs"]
mod tests;
