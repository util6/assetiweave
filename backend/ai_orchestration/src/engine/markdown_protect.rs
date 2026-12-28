//! Deterministic Markdown segmenter and placeholder protector shared by
//! `prompt.optimization` and `translation.card` (ADR-0031 T04/T05).
//!
//! Guarantees that fenced/indented code blocks remain byte-for-byte untouched and
//! inline code, template variables, URLs, and POSIX/Windows file paths are replaced
//! with `__AIW_PH_{n}__` placeholders verified strictly on return (zero loss, zero
//! duplication, zero fabrication).

use std::collections::{BTreeMap, BTreeSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

const PLACEHOLDER_PREFIX: &str = "__AIW_PH_";
const PLACEHOLDER_SUFFIX: &str = "__";

/// One chunk produced by [`protect_markdown`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MarkdownChunk {
    /// Verbatim untouched text (code blocks, blank-line separators, whitespace).
    Frozen(String),
    /// Translatable or optimizable prose segment carrying `__AIW_PH_{n}__` tokens.
    Segment { id: String, template: String },
}

/// Wire representation of one segment sent to the model.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
pub struct TranslatableSegment {
    pub id: String,
    pub text: String,
}

/// Wire representation of one segment returned by the model.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
pub struct ReturnedSegment {
    pub id: String,
    pub text: String,
}

/// Complete protected Markdown representation ready for verification & restoration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProtectedMarkdown {
    pub chunks: Vec<MarkdownChunk>,
    pub placeholders: BTreeMap<String, String>,
}

impl ProtectedMarkdown {
    /// Returns every translatable segment in document order.
    pub fn translatable_segments(&self) -> Vec<TranslatableSegment> {
        self.chunks
            .iter()
            .filter_map(|chunk| match chunk {
                MarkdownChunk::Segment { id, template } => Some(TranslatableSegment {
                    id: id.clone(),
                    text: template.clone(),
                }),
                MarkdownChunk::Frozen(_) => None,
            })
            .collect()
    }

    /// Returns `true` when there is no prose left to send to a model (e.g. code-only input).
    pub fn is_all_frozen(&self) -> bool {
        !self
            .chunks
            .iter()
            .any(|chunk| matches!(chunk, MarkdownChunk::Segment { .. }))
    }

    /// Reconstructs the original input byte-for-byte without any model call.
    pub fn restore_verbatim(&self) -> String {
        let mut out = String::new();
        for chunk in &self.chunks {
            match chunk {
                MarkdownChunk::Frozen(raw) => out.push_str(raw),
                MarkdownChunk::Segment { template, .. } => {
                    out.push_str(&replace_placeholders(template, &self.placeholders));
                }
            }
        }
        out
    }
}

/// Freezes fenced/indented code blocks and replaces inline protected spans with
/// unique `__AIW_PH_{n}__` tokens.
pub fn protect_markdown(input: &str) -> ProtectedMarkdown {
    let mut chunks = Vec::new();
    let mut placeholders = BTreeMap::new();
    let mut next_ph: usize = 0;
    let mut next_seg: usize = 0;

    let lines = split_lines_preserving_endings(input);
    let mut idx = 0;
    let mut prose_buf = String::new();
    let mut after_blank_or_start = true;

    let flush_prose = |buf: &mut String,
                       chunks: &mut Vec<MarkdownChunk>,
                       placeholders: &mut BTreeMap<String, String>,
                       next_ph: &mut usize,
                       next_seg: &mut usize| {
        if buf.is_empty() {
            return;
        }
        let raw = std::mem::take(buf);
        // Preserve leading and trailing blank/whitespace-only boundaries verbatim.
        let lead_len = raw
            .bytes()
            .take_while(|b| *b == b'\n' || *b == b'\r')
            .count();
        let trail_start = raw
            .bytes()
            .rposition(|b| b != b'\n' && b != b'\r')
            .map_or(lead_len, |pos| pos + 1);
        let lead = &raw[..lead_len];
        let body = &raw[lead_len..trail_start.max(lead_len)];
        let trail = &raw[trail_start.max(lead_len)..];

        if !lead.is_empty() {
            chunks.push(MarkdownChunk::Frozen(lead.to_string()));
        }
        if !body.is_empty() {
            if body.trim().is_empty() {
                chunks.push(MarkdownChunk::Frozen(body.to_string()));
            } else {
                let id = format!("s{next_seg}");
                *next_seg += 1;
                let template = protect_inline_spans(body, placeholders, next_ph);
                chunks.push(MarkdownChunk::Segment { id, template });
            }
        }
        if !trail.is_empty() {
            chunks.push(MarkdownChunk::Frozen(trail.to_string()));
        }
    };

    while idx < lines.len() {
        let line = lines[idx];
        let line_no_eol = strip_eol(line);

        if let Some((fence_char, fence_len)) = parse_fence_open(line_no_eol) {
            flush_prose(
                &mut prose_buf,
                &mut chunks,
                &mut placeholders,
                &mut next_ph,
                &mut next_seg,
            );
            let mut block = String::from(line);
            idx += 1;
            while idx < lines.len() {
                let cur = lines[idx];
                block.push_str(cur);
                idx += 1;
                if is_fence_close(strip_eol(cur), fence_char, fence_len) {
                    break;
                }
            }
            chunks.push(MarkdownChunk::Frozen(block));
            after_blank_or_start = false;
            continue;
        }

        if after_blank_or_start && is_indented_code_line(line_no_eol) {
            flush_prose(
                &mut prose_buf,
                &mut chunks,
                &mut placeholders,
                &mut next_ph,
                &mut next_seg,
            );
            let mut block = String::from(line);
            idx += 1;
            let mut pending_blanks = String::new();
            while idx < lines.len() {
                let cur = lines[idx];
                let cur_no_eol = strip_eol(cur);
                if cur_no_eol.trim().is_empty() {
                    pending_blanks.push_str(cur);
                    idx += 1;
                } else if is_indented_code_line(cur_no_eol) {
                    block.push_str(&pending_blanks);
                    pending_blanks.clear();
                    block.push_str(cur);
                    idx += 1;
                } else {
                    break;
                }
            }
            chunks.push(MarkdownChunk::Frozen(block));
            if !pending_blanks.is_empty() {
                chunks.push(MarkdownChunk::Frozen(pending_blanks));
                after_blank_or_start = true;
            } else {
                after_blank_or_start = false;
            }
            continue;
        }

        if line_no_eol.trim().is_empty() {
            flush_prose(
                &mut prose_buf,
                &mut chunks,
                &mut placeholders,
                &mut next_ph,
                &mut next_seg,
            );
            chunks.push(MarkdownChunk::Frozen(line.to_string()));
            after_blank_or_start = true;
            idx += 1;
            continue;
        }

        prose_buf.push_str(line);
        after_blank_or_start = false;
        idx += 1;
    }

    flush_prose(
        &mut prose_buf,
        &mut chunks,
        &mut placeholders,
        &mut next_ph,
        &mut next_seg,
    );

    ProtectedMarkdown {
        chunks,
        placeholders,
    }
}

/// Strictly verifies 1:1 segment ID alignment and exact placeholder multiset equality,
/// returning the restored Markdown string or human-readable diagnostics for repair-once.
pub fn verify_and_restore(
    protected: &ProtectedMarkdown,
    returned: &[ReturnedSegment],
) -> Result<String, Vec<String>> {
    let mut diagnostics = Vec::new();
    let mut expected_map: BTreeMap<&str, &str> = BTreeMap::new();
    for chunk in &protected.chunks {
        if let MarkdownChunk::Segment { id, template } = chunk {
            expected_map.insert(id.as_str(), template.as_str());
        }
    }

    let mut returned_map: BTreeMap<&str, &str> = BTreeMap::new();
    for seg in returned {
        if !expected_map.contains_key(seg.id.as_str()) {
            diagnostics.push(format!("unexpected extra segment id '{}'", seg.id));
            continue;
        }
        if returned_map
            .insert(seg.id.as_str(), seg.text.as_str())
            .is_some()
        {
            diagnostics.push(format!("duplicate segment id '{}'", seg.id));
        }
    }

    for expected_id in expected_map.keys() {
        if !returned_map.contains_key(expected_id) {
            diagnostics.push(format!("missing segment id '{expected_id}'"));
            continue;
        }
        let expected_counts = count_placeholder_tokens(expected_map[expected_id]);
        let actual_counts = count_placeholder_tokens(returned_map[expected_id]);
        let mut all_tokens: BTreeSet<&str> = BTreeSet::new();
        for token in expected_counts.keys().chain(actual_counts.keys()) {
            all_tokens.insert(token.as_str());
        }
        for token in all_tokens {
            let exp = expected_counts.get(token).copied().unwrap_or(0);
            let act = actual_counts.get(token).copied().unwrap_or(0);
            if exp == 0 && act > 0 {
                diagnostics.push(format!(
                    "segment '{expected_id}' contains fabricated placeholder '{token}'"
                ));
            } else if act < exp {
                diagnostics.push(format!(
                    "segment '{expected_id}' dropped placeholder '{token}' (expected {exp}, got {act})"
                ));
            } else if act > exp {
                diagnostics.push(format!(
                    "segment '{expected_id}' duplicated placeholder '{token}' (expected {exp}, got {act})"
                ));
            }
        }
    }

    if !diagnostics.is_empty() {
        return Err(diagnostics);
    }

    let mut out = String::new();
    for chunk in &protected.chunks {
        match chunk {
            MarkdownChunk::Frozen(raw) => out.push_str(raw),
            MarkdownChunk::Segment { id, .. } => {
                let text = returned_map[id.as_str()];
                out.push_str(&replace_placeholders(text, &protected.placeholders));
            }
        }
    }
    Ok(out)
}

fn split_lines_preserving_endings(input: &str) -> Vec<&str> {
    if input.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let bytes = input.as_bytes();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            out.push(&input[start..=i]);
            i += 1;
            start = i;
        } else if bytes[i] == b'\r' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                out.push(&input[start..=i + 1]);
                i += 2;
            } else {
                out.push(&input[start..=i]);
                i += 1;
            }
            start = i;
        } else {
            i += 1;
        }
    }
    if start < bytes.len() {
        out.push(&input[start..]);
    }
    out
}

fn strip_eol(line: &str) -> &str {
    line.trim_end_matches(['\r', '\n'])
}

fn parse_fence_open(line: &str) -> Option<(char, usize)> {
    let bytes = line.as_bytes();
    let leading_spaces = bytes.iter().take_while(|b| **b == b' ').count();
    if leading_spaces > 3 {
        return None;
    }
    let rest = &line[leading_spaces..];
    let first = rest.chars().next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let len = rest.chars().take_while(|c| *c == first).count();
    if len < 3 {
        return None;
    }
    // CommonMark forbids backticks in the info string of a backtick fence.
    if first == '`' && rest[len..].contains('`') {
        return None;
    }
    Some((first, len))
}

fn is_fence_close(line: &str, fence_char: char, min_len: usize) -> bool {
    let bytes = line.as_bytes();
    let leading_spaces = bytes.iter().take_while(|b| **b == b' ').count();
    if leading_spaces > 3 {
        return false;
    }
    let rest = &line[leading_spaces..];
    let len = rest.chars().take_while(|c| *c == fence_char).count();
    len >= min_len && rest[len..].trim().is_empty()
}

fn is_indented_code_line(line: &str) -> bool {
    (line.starts_with("    ") || line.starts_with('\t')) && !line.trim().is_empty()
}

fn protect_inline_spans(
    input: &str,
    placeholders: &mut BTreeMap<String, String>,
    next_ph: &mut usize,
) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let bytes = input.as_bytes();

    while i < bytes.len() {
        let rest = &input[i..];
        let prev = input[..i].chars().next_back();

        // 0. Literal placeholder-shaped tokens inside user input.
        if let Some(end) = match_placeholder_token(rest) {
            push_placeholder(&mut out, &rest[..end], placeholders, next_ph);
            i += end;
            continue;
        }

        // 1. Inline backtick code spans (supports single and multi-backtick spans).
        if bytes[i] == b'`' {
            if let Some(end) = match_inline_code(rest) {
                push_placeholder(&mut out, &rest[..end], placeholders, next_ph);
                i += end;
                continue;
            }
        }

        // 2. Template variables: `{{...}}`, `${...}`, `{identifier}`.
        if let Some(end) = match_template_var(rest) {
            push_placeholder(&mut out, &rest[..end], placeholders, next_ph);
            i += end;
            continue;
        }

        // 3. URLs (`http://` / `https://`).
        if (rest.starts_with("http://") || rest.starts_with("https://"))
            && prev.is_none_or(is_url_or_path_boundary)
        {
            if let Some(end) = match_url(rest) {
                push_placeholder(&mut out, &rest[..end], placeholders, next_ph);
                i += end;
                continue;
            }
        }

        // 4. Windows and POSIX file paths.
        if prev.is_none_or(is_url_or_path_boundary) {
            if let Some(end) = match_file_path(rest) {
                push_placeholder(&mut out, &rest[..end], placeholders, next_ph);
                i += end;
                continue;
            }
        }

        let ch = rest.chars().next().expect("non-empty rest");
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn push_placeholder(
    out: &mut String,
    original: &str,
    placeholders: &mut BTreeMap<String, String>,
    next_ph: &mut usize,
) {
    let token = format!("{PLACEHOLDER_PREFIX}{next_ph}{PLACEHOLDER_SUFFIX}");
    *next_ph += 1;
    placeholders.insert(token.clone(), original.to_string());
    out.push_str(&token);
}

fn match_placeholder_token(rest: &str) -> Option<usize> {
    let after_prefix = rest.strip_prefix(PLACEHOLDER_PREFIX)?;
    let digit_len = after_prefix.bytes().take_while(u8::is_ascii_digit).count();
    if digit_len == 0 {
        return None;
    }
    let after_digits = &after_prefix[digit_len..];
    if after_digits.starts_with(PLACEHOLDER_SUFFIX) {
        Some(PLACEHOLDER_PREFIX.len() + digit_len + PLACEHOLDER_SUFFIX.len())
    } else {
        None
    }
}

fn match_inline_code(rest: &str) -> Option<usize> {
    let tick_len = rest.bytes().take_while(|b| *b == b'`').count();
    if tick_len == 0 {
        return None;
    }
    let bytes = rest.as_bytes();
    let mut i = tick_len;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            let run = bytes[i..].iter().take_while(|b| **b == b'`').count();
            if run == tick_len {
                return Some(i + run);
            }
            i += run;
        } else {
            i += 1;
        }
    }
    None
}

fn match_template_var(rest: &str) -> Option<usize> {
    if let Some(after) = rest.strip_prefix("{{") {
        let close = after.find("}}")?;
        let inner = &after[..close];
        if !inner.is_empty() && !inner.contains(['\n', '\r']) && inner.len() <= 128 {
            return Some(2 + close + 2);
        }
        return None;
    }
    if let Some(after) = rest.strip_prefix("${") {
        let close = after.find('}')?;
        let inner = &after[..close];
        if !inner.is_empty() && !inner.contains(['\n', '\r']) && inner.len() <= 128 {
            return Some(2 + close + 1);
        }
        return None;
    }
    if let Some(after) = rest.strip_prefix('{') {
        let close = after.find('}')?;
        let inner = &after[..close];
        let mut chars = inner.chars();
        let first = chars.next()?;
        if (first.is_ascii_alphabetic() || first == '_')
            && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
            && inner.len() <= 64
        {
            return Some(1 + close + 1);
        }
    }
    None
}

fn match_url(rest: &str) -> Option<usize> {
    let raw_end = rest
        .char_indices()
        .find(|(_, c)| is_span_terminator(*c))
        .map_or(rest.len(), |(idx, _)| idx);
    let trimmed = trim_trailing_punctuation(&rest[..raw_end]);
    let after_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))?;
    if after_scheme.is_empty() {
        return None;
    }
    Some(trimmed.len())
}

fn match_file_path(rest: &str) -> Option<usize> {
    // Windows absolute path: e.g. `C:\Users\foo\bar.rs`
    let bytes = rest.as_bytes();
    if bytes.len() >= 4 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\' {
        let raw_end = rest
            .char_indices()
            .find(|(_, c)| is_span_terminator(*c) || matches!(c, '|' | '?' | '*'))
            .map_or(rest.len(), |(idx, _)| idx);
        let trimmed = trim_trailing_punctuation(&rest[..raw_end]);
        return (trimmed.len() >= 4).then_some(trimmed.len());
    }

    // POSIX absolute or relative anchored path: `/...`, `~/...`, `./...`, `../...`
    if rest.starts_with("~/") || rest.starts_with("./") || rest.starts_with("../") {
        let raw_end = rest
            .char_indices()
            .find(|(_, c)| is_span_terminator(*c))
            .map_or(rest.len(), |(idx, _)| idx);
        let trimmed = trim_trailing_punctuation(&rest[..raw_end]);
        let prefix_len = if rest.starts_with("../") { 3 } else { 2 };
        return (trimmed.len() > prefix_len).then_some(trimmed.len());
    }

    if bytes.len() >= 3 && bytes[0] == b'/' && is_path_segment_char(bytes[1] as char) {
        let raw_end = rest
            .char_indices()
            .find(|(_, c)| is_span_terminator(*c))
            .map_or(rest.len(), |(idx, _)| idx);
        let trimmed = trim_trailing_punctuation(&rest[..raw_end]);
        // Avoid capturing bare words like `/and` unless multi-segment or extension-bearing.
        let inner = &trimmed[1..];
        let has_slash = inner.contains('/');
        let has_ext = inner.contains('.') && inner.len() >= 3;
        if (has_slash || has_ext) && inner.chars().all(|c| is_path_segment_char(c) || c == '/') {
            return Some(trimmed.len());
        }
    }

    // Relative multi-segment repo path with a file extension, e.g. `backend/src/lib.rs`
    if bytes
        .first()
        .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
    {
        let raw_end = rest
            .char_indices()
            .find(|(_, c)| is_span_terminator(*c))
            .map_or(rest.len(), |(idx, _)| idx);
        let trimmed = trim_trailing_punctuation(&rest[..raw_end]);
        if let Some((dir_part, file_part)) = trimmed.rsplit_once('/') {
            if !dir_part.is_empty()
                && !trimmed.contains("://")
                && dir_part
                    .chars()
                    .all(|c| is_path_segment_char(c) || c == '/')
                && file_part.chars().all(is_path_segment_char)
                && file_part.contains('.')
                && !file_part.starts_with('.')
                && !file_part.ends_with('.')
            {
                return Some(trimmed.len());
            }
        }
    }

    None
}

fn is_url_or_path_boundary(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '(' | '['
                | '<'
                | '"'
                | '\''
                | ':'
                | ';'
                | ','
                | '，'
                | '。'
                | '；'
                | '：'
                | '（'
                | '【'
                | '「'
                | '『'
                | '、'
                | '='
                | '`'
        )
}

fn is_span_terminator(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '<' | '>'
                | '"'
                | '\''
                | '`'
                | '。'
                | '，'
                | '；'
                | '：'
                | '！'
                | '？'
                | '）'
                | '（'
                | '【'
                | '】'
                | '「'
                | '」'
                | '『'
                | '』'
                | '、'
        )
}

fn is_path_segment_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '@' | '+')
}

fn trim_trailing_punctuation(raw: &str) -> &str {
    let mut s = raw;
    while let Some(last) = s.chars().next_back() {
        let strip_simple = matches!(last, '.' | ',' | ';' | ':' | '!' | '?');
        let strip_unbalanced = match last {
            ')' => s.matches(')').count() > s.matches('(').count(),
            ']' => s.matches(']').count() > s.matches('[').count(),
            '}' => s.matches('}').count() > s.matches('{').count(),
            _ => false,
        };
        if strip_simple || strip_unbalanced {
            s = &s[..s.len() - last.len_utf8()];
        } else {
            break;
        }
    }
    s
}

fn count_placeholder_tokens(text: &str) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    let mut i = 0;
    while i < text.len() {
        if let Some(pos) = text[i..].find(PLACEHOLDER_PREFIX) {
            let start = i + pos;
            if let Some(len) = match_placeholder_token(&text[start..]) {
                let token = &text[start..start + len];
                *counts.entry(token.to_string()).or_insert(0) += 1;
                i = start + len;
                continue;
            }
            i = start + PLACEHOLDER_PREFIX.len();
        } else {
            break;
        }
    }
    counts
}

fn replace_placeholders(text: &str, placeholders: &BTreeMap<String, String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        if let Some(pos) = text[i..].find(PLACEHOLDER_PREFIX) {
            let start = i + pos;
            out.push_str(&text[i..start]);
            if let Some(len) = match_placeholder_token(&text[start..]) {
                let token = &text[start..start + len];
                if let Some(original) = placeholders.get(token) {
                    out.push_str(original);
                } else {
                    out.push_str(token);
                }
                i = start + len;
                continue;
            }
            out.push_str(PLACEHOLDER_PREFIX);
            i = start + PLACEHOLDER_PREFIX.len();
        } else {
            out.push_str(&text[i..]);
            break;
        }
    }
    out
}

#[cfg(test)]
#[path = "markdown_protect_tests.rs"]
mod tests;
